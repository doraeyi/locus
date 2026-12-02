use super::*;

// ---- selection statistics --------------------------------------------------

impl ResultGrid {
    /// The range changed: forget the numbers and, for two or more cells, count in short
    /// slices on the UI thread (no copy of the data, the grid stays responsive).
    pub fn range_changed(&mut self, cx: &mut Context<TableState<Self>>) {
        let had = self.sel_summary.take().is_some();
        self.sel_job = None;
        self.sel_task = None;
        let multi = self
            .range_bounds()
            .filter(|(r, c)| r.start() != r.end() || c.start() != c.end());
        if let Some((rs, cs)) = multi {
            self.sel_job = Some(SelJob {
                r1: *rs.end(),
                c0: *cs.start(),
                c1: *cs.end(),
                next: *rs.start(),
                acc: Default::default(),
            });
            self.sel_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(STATS_DELAY).await;
                loop {
                    let Ok(done) = this.update(cx, |t, cx| {
                        let done = t
                            .delegate_mut()
                            .stats_step(std::time::Duration::from_millis(3));
                        if done {
                            t.delegate().up(GridUp::Stats, cx);
                        }
                        done
                    }) else {
                        break;
                    };
                    if done {
                        break;
                    }
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(1))
                        .await;
                }
            }));
        }
        if had {
            self.up(GridUp::Stats, cx);
        }
    }

    /// Counts for about `budget`; true when the whole range is done (and `sel_summary` set).
    fn stats_step(&mut self, budget: std::time::Duration) -> bool {
        let Some(mut job) = self.sel_job.take() else {
            return true;
        };
        let t0 = std::time::Instant::now();
        let mut n = 0usize;
        while job.next <= job.r1 {
            let r = job.next;
            for c in job.c0..=job.c1 {
                self.stat_cell(r, c, &mut job.acc);
            }
            job.next += 1;
            n += 1;
            if n.is_multiple_of(64) && t0.elapsed() >= budget {
                break;
            }
        }
        if job.next > job.r1 {
            self.sel_summary = Some(job.acc.summary());
            true
        } else {
            self.sel_job = Some(job);
            false
        }
    }

    fn stat_cell(&self, r: usize, c: usize, acc: &mut locus_core::grid::selstats::Stats) {
        match self.source_row(r) {
            Some(src) => match self.staged.cells.get(&(src, c)) {
                Some(v) => acc.add(v.as_deref()),
                None => match self.rs.cell(src, c) {
                    Cell::Null => acc.add(None),
                    Cell::Text(s) => acc.add(Some(s)),
                    Cell::Bytes(_) => acc.add(Some("")),
                },
            },
            None => acc.add(self.value(r, c).as_deref()),
        }
    }
}
