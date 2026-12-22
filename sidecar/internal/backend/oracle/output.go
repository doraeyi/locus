package oracle

import (
	"context"
	"database/sql/driver"
	"errors"
	"strings"
	"time"

	go_ora "github.com/sijms/go-ora/v2"
	"github.com/sijms/go-ora/v2/network"

	"sidecar/internal/proto"
)

// DBMS_OUTPUT: the server collects what PL/SQL prints in a buffer of the
// session and sends nothing by itself. The buffer is switched on when a
// connection opens and read after every statement that can print, like
// SQL*Plus with SERVEROUTPUT ON.

const outputTimeout = 15 * time.Second

// connector switches DBMS_OUTPUT on (without a size limit) on every new
// connection. A user without the right to run it just gets no output.
type connector struct{ driver.Connector }

func (c connector) Connect(ctx context.Context) (driver.Conn, error) {
	conn, err := c.Connector.Connect(ctx)
	if err != nil {
		return nil, err
	}
	if e, ok := conn.(driver.ExecerContext); ok {
		_, err := e.ExecContext(ctx, "BEGIN DBMS_OUTPUT.ENABLE(NULL); END;", nil)
		var oe *network.OracleError
		if err != nil && !errors.As(err, &oe) {
			conn.Close()
			return nil, err
		}
	}
	return conn, nil
}

// readOutput returns the collected lines, each ended by a line feed: in :buf
// when they are short (go-ora takes at most 8191 characters in a string), else
// in the CLOB :big. :more = 1: it stopped at half a million characters.
const readOutput = `DECLARE
  l VARCHAR2(32767); s INTEGER; b VARCHAR2(32767); c CLOB; m INTEGER := 0;
BEGIN
  LOOP
    DBMS_OUTPUT.GET_LINE(l, s);
    EXIT WHEN s <> 0;
    IF NVL(LENGTHB(b), 0) + NVL(LENGTHB(l), 0) > 8000 THEN
      c := c || b; c := c || l; c := c || CHR(10);
      b := NULL;
    ELSE
      b := b || l || CHR(10);
    END IF;
    IF LENGTH(c) > 500000 THEN
      m := 1;
      EXIT;
    END IF;
  END LOOP;
  IF c IS NULL THEN :buf := b; ELSE :big := c || b; END IF;
  :more := m;
END;`

// output empties the session's buffer and hands every line to emit (nil: the
// lines are dropped). It has its own deadline: the statement has already
// ended, so a cancel that comes now must not leave a half-read answer.
func (s *session) output(ctx context.Context, emit func(string)) {
	if s.broken || s.db.noOutput.Load() {
		return
	}
	ctx, cancel := context.WithTimeout(context.WithoutCancel(ctx), outputTimeout)
	defer cancel()
	for {
		var buf string
		var big go_ora.Clob
		var more int64
		_, err := s.runner().ExecContext(ctx, readOutput,
			go_ora.Out{Dest: &buf, Size: 32767}, go_ora.Out{Dest: &big, Size: 1 << 20}, go_ora.Out{Dest: &more})
		if err != nil {
			var oe *network.OracleError
			if !errors.As(err, &oe) {
				s.broken = true
			} else if oe.ErrCode == 6550 {
				s.db.noOutput.Store(true) // DBMS_OUTPUT is not there for this user
			}
			return
		}
		if big.Valid {
			buf = big.String
		}
		if emit != nil && buf != "" {
			for _, l := range strings.Split(strings.TrimSuffix(buf, "\n"), "\n") {
				emit(l)
			}
		}
		if more == 0 {
			s.unread = false
			return
		}
	}
}

// printed passes on what the statement printed.
func (r *results) printed(before bool) {
	if r.report {
		r.report = false
		r.sess.output(r.ctx, func(l string) { r.notice(before, l) })
	}
}

// failed ends the call with err, after what was printed up to the error. A
// cancelled statement or a lost connection is not asked.
func (r *results) failed(err error, before bool) {
	r.err = err
	if r.ctx.Err() == nil && Classify(err).Kind == proto.KindQuery {
		r.printed(before)
	}
}

// isCall reports whether the statement is a PL/SQL block or a CALL.
func isCall(sql string) bool {
	switch firstWord(sql) {
	case "BEGIN", "DECLARE", "CALL":
		return true
	}
	return false
}

// canPrint reports whether PL/SQL may run in the statement: everything but
// definitions and session or transaction control.
func canPrint(sql string) bool {
	switch firstWord(sql) {
	case "CREATE", "ALTER", "DROP", "TRUNCATE", "RENAME", "COMMENT", "GRANT", "REVOKE", "PURGE",
		"SET", "SAVEPOINT", "COMMIT", "ROLLBACK", "LOCK", "EXPLAIN", "ANALYZE":
		return false
	}
	return true
}
