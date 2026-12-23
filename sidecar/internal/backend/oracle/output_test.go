package oracle

import (
	"context"
	"errors"
	"os"
	"slices"
	"strconv"
	"strings"
	"testing"
	"time"

	"sidecar/internal/backend"
	"sidecar/internal/proto"
)

func TestCanPrint(t *testing.T) {
	for sql, want := range map[string][2]bool{ // canPrint, isCall
		"BEGIN p; END;":                 {true, true},
		"-- c\ndeclare x int; begin":    {true, true},
		"call p()":                      {true, true},
		"<<l>> BEGIN NULL; END;":        {true, false},
		"SELECT f(1) FROM DUAL":         {true, false},
		"insert into t values (1)":      {true, false},
		"CREATE PROCEDURE p IS BEGIN x": {false, false},
		"alter session set x = 1":       {false, false},
		"SAVEPOINT a":                   {false, false},
	} {
		if got := [2]bool{canPrint(sql), isCall(sql)}; got != want {
			t.Errorf("%q: %v, want %v", sql, got, want)
		}
	}
}

// Prints only; with ORACLE_TEST_WRITE=1 it also makes and drops the function
// WB_TEST_PRINTS.
func TestLiveOutput(t *testing.T) {
	host := os.Getenv("ORACLE_TEST_HOST")
	if host == "" {
		t.Skip("ORACLE_TEST_HOST is not set")
	}
	port, _ := strconv.Atoi(os.Getenv("ORACLE_TEST_PORT"))
	cfg := backend.Config{Host: host, Port: port, Database: os.Getenv("ORACLE_TEST_SERVICE"),
		User: os.Getenv("ORACLE_TEST_USER"), Password: os.Getenv("ORACLE_TEST_PASSWORD")}
	ctx, cancel := context.WithTimeout(context.Background(), 60*time.Second)
	defer cancel()
	be, err := Open(ctx, cfg)
	if err != nil {
		t.Fatal(Classify(err), err)
	}
	defer be.Close()
	s, err := be.Acquire(ctx)
	if err != nil {
		t.Fatal(err)
	}
	bound := false
	// run gives what was printed, the results in between, and the error.
	run := func(sql string, params ...proto.Param) ([]string, error) {
		t.Helper()
		rows, err := s.Query(ctx, sql, params)
		if err != nil {
			t.Fatal(err)
		}
		defer rows.Close()
		var got []string
		rows.(backend.Noticer).OnNotice(func(before bool, text string) {
			got = append(got, strconv.FormatBool(before)+" "+text)
		}, bound)
		for rows.NextResult() {
			if len(rows.Columns()) == 0 {
				got = append(got, "affected")
				continue
			}
			got = append(got, "rows")
			for rows.Next() {
			}
		}
		return got, rows.Err()
	}
	check := func(got []string, want ...string) {
		t.Helper()
		if !slices.Equal(got, want) {
			t.Errorf("got  %q\nwant %q", got, want)
		}
	}
	put := func(s string) string { return "DBMS_OUTPUT.PUT_LINE('" + s + "');" }

	got, err := run("BEGIN " + put("學生") + put("") + put("two") + " END;")
	if err != nil {
		t.Fatal(err)
	}
	check(got, "true 學生", "true ", "true two", "affected")
	// Nothing printed, nothing left over.
	got, _ = run("SELECT 1 FROM DUAL")
	check(got, "rows")
	// A function called by a query prints under that query.
	if os.Getenv("ORACLE_TEST_WRITE") == "1" {
		const fn = "WB_TEST_PRINTS"
		if _, err := run("CREATE FUNCTION " + fn + " RETURN NUMBER IS BEGIN " + put("in f") + " RETURN 1; END;"); err != nil {
			t.Fatal(err)
		}
		got, err = run("SELECT " + fn + " FROM DUAL")
		// With a bound value the output is read when the host asks for it; when it does
		// not, the next statement does not show it as its own.
		one := proto.Param{Kind: proto.ParamText, Data: []byte("1")}
		quiet, err1 := run("SELECT "+fn+" FROM DUAL WHERE 1 = ?", one)
		check(quiet, "rows")
		bound = true
		asked, err2 := run("SELECT "+fn+" FROM DUAL WHERE 1 = ?", one)
		check(asked, "rows", "false in f")
		if _, e := run("CREATE TABLE WB_TEST_PRINTED (A NUMBER)"); e != nil {
			t.Error(e)
		}
		dml, err3 := run("INSERT INTO WB_TEST_PRINTED SELECT "+fn+" FROM DUAL WHERE 1 = ?", one)
		check(dml, "true in f", "affected")
		if _, e := run("DROP TABLE WB_TEST_PRINTED PURGE"); e != nil {
			t.Error(e)
		}
		bound = false
		if e := errors.Join(err1, err2, err3); e != nil {
			t.Error(e)
		}
		if _, e := run("DROP FUNCTION " + fn); e != nil {
			t.Error(e)
		}
		if err != nil {
			t.Error(err)
		}
		check(got, "rows", "false in f")
	}
	// Printed before the error, and a block with a bound value.
	got, err = run("BEGIN " + put("so far") + " RAISE_APPLICATION_ERROR(-20001, 'x'); END;")
	check(got, "true so far")
	if f := Classify(err); f.Code != 20001 {
		t.Errorf("want ORA-20001, got %v", err)
	}
	got, err = run("BEGIN DBMS_OUTPUT.PUT_LINE('v ' || ?); END;", proto.Param{Kind: proto.ParamText, Data: []byte("7")})
	if err != nil {
		t.Error(err)
	}
	check(got, "true v 7", "affected")
	// More than one VARCHAR2 can hold: every line whole and in order.
	got, err = run("BEGIN FOR i IN 1..50 LOOP DBMS_OUTPUT.PUT_LINE(i || RPAD('學', 4000, 'x')); END LOOP; DBMS_OUTPUT.PUT_LINE(RPAD('y', 32767, 'y')); END;")
	if err != nil || len(got) != 52 {
		t.Fatalf("%d lines, %v", len(got), err)
	}
	for i, l := range got[:50] {
		if !strings.HasPrefix(l, "true "+strconv.Itoa(i+1)+"學") || !strings.HasSuffix(l, "xxx") {
			t.Fatalf("line %d: %.20q", i, l)
		}
	}
	if len(got[50]) != 5+32767 {
		t.Errorf("long line: %d bytes", len(got[50]))
	}
	// Many short lines, over several reads.
	got, err = run("BEGIN FOR i IN 1..60000 LOOP DBMS_OUTPUT.PUT_LINE('line number ' || i); END LOOP; END;")
	if err != nil || len(got) != 60001 || got[59999] != "true line number 60000" {
		t.Errorf("%d lines, %v", len(got), err)
	}
	// Inside a transaction the output is read on it, and it stays open.
	check(first(run("START TRANSACTION")), "affected")
	check(first(run("BEGIN "+put("tx")+" END;")), "true tx", "affected")
	if s.(*session).tx == nil {
		t.Error("the transaction ended")
	}
	check(first(run("ROLLBACK")), "affected")

	// What nobody read must not turn up later on the same (pooled) connection.
	id, _ := s.ID(ctx)
	rows, _ := s.Query(ctx, "BEGIN "+put("stale")+" END;", nil)
	rows.NextResult() // no receiver
	rows.Close()
	s.Close(false)
	if s, err = be.Acquire(ctx); err != nil {
		t.Fatal(err)
	}
	defer s.Close(false)
	if again, _ := s.ID(ctx); again != id {
		t.Fatalf("another connection: %d, %d", id, again)
	}
	check(first(run("BEGIN NULL; END;")), "affected")
}

func first(got []string, _ error) []string { return got }
