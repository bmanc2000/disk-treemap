//! Bytes per file category under a folder, counted on a background thread so a large drive
//! never stalls the UI. While a scan runs the count is refreshed every couple of seconds.

use crate::app::key;
use dtm_core::{Category, DirNode};
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Categories with their byte totals, largest first. Categories with no bytes are left out.
pub type Totals = Vec<(Category, u64)>;

/// (scan generation, folder identity): folder identities are only unique within one scan.
type Key = (u64, usize);

const REFRESH: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Breakdown {
    generation: u64,
    /// The last count started: for which folder, when, and whether the scan had finished.
    requested: Option<(Key, Instant, bool)>,
    busy: Arc<AtomicBool>,
    result: Arc<Mutex<Option<(Key, Totals)>>>,
}

impl Breakdown {
    /// Forget everything; call when a new scan starts.
    pub fn invalidate(&mut self) {
        self.generation += 1;
        self.requested = None;
    }

    /// The totals for `dir`, if they have been counted. Starts a count when needed.
    pub fn get(
        &mut self,
        dir: &Arc<DirNode>,
        finished: bool,
        ctx: &egui::Context,
    ) -> Option<Totals> {
        let k = (self.generation, key(dir));
        let due = match &self.requested {
            None => true,
            Some((rk, at, was_finished)) => {
                *rk != k || (finished && !was_finished) || (!finished && at.elapsed() > REFRESH)
            }
        };
        if due && !self.busy.swap(true, Ordering::AcqRel) {
            self.requested = Some((k, Instant::now(), finished));
            let (dir, busy, slot, ctx) = (
                dir.clone(),
                self.busy.clone(),
                self.result.clone(),
                ctx.clone(),
            );
            std::thread::spawn(move || {
                let totals = count(&dir);
                *slot.lock().unwrap() = Some((k, totals));
                busy.store(false, Ordering::Release);
                ctx.request_repaint();
            });
        }
        self.result
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(rk, _)| *rk == k)
            .map(|(_, t)| t.clone())
    }
}

fn count(dir: &Arc<DirNode>) -> Totals {
    let mut by = [0u64; Category::ALL.len()];
    let mut stack = vec![dir.clone()];
    while let Some(d) = stack.pop() {
        for f in d.files().iter() {
            by[Category::from_name(&f.name) as usize] += f.size;
        }
        stack.extend(d.children().iter().cloned());
    }
    let mut totals: Totals = Category::ALL
        .iter()
        .zip(by)
        .filter(|(_, b)| *b > 0)
        .map(|(c, b)| (*c, b))
        .collect();
    totals.sort_by_key(|t| std::cmp::Reverse(t.1));
    totals
}
