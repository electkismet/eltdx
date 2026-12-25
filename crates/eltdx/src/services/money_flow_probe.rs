//! Source rotation shared by strict and legacy money-flow recovery. Connection
//! ownership and error policy belong to the caller's existing transport domain.
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use crate::error::{Error, ErrorKind};

pub(crate) struct ProbeState {
    pub(crate) maximum: usize,
    counters: Mutex<ProbeCounters>,
}

#[derive(Default)]
struct ProbeCounters {
    cursor: usize,
    reserved: usize,
    scopes: HashMap<usize, usize>,
}

impl ProbeState {
    pub(crate) fn new(maximum: usize) -> Self {
        Self {
            maximum,
            counters: Mutex::new(ProbeCounters::default()),
        }
    }

    pub(crate) fn order(&self, total: usize) -> crate::Result<ProbeOrder> {
        if total == 0 {
            return Ok(ProbeOrder::new(0, 0, 0));
        }
        let mut counters = self.lock()?;
        let start = counters.cursor % total;
        counters.cursor = counters
            .cursor
            .checked_add(1)
            .ok_or_else(|| Error::new(ErrorKind::LimitExceeded, "probe cursor overflows"))?;
        Ok(ProbeOrder::new(total, start, total))
    }

    pub(crate) fn take(&self, scope: usize) -> crate::Result<bool> {
        let mut counters = self.lock()?;
        if counters.reserved >= self.maximum
            || counters.scopes.get(&scope).copied().unwrap_or(0) >= 3
        {
            return Ok(false);
        }
        counters.scopes.try_reserve(1).map_err(|error| {
            Error::new(
                ErrorKind::LimitExceeded,
                "unable to reserve money-flow probe scopes",
            )
            .with_source(error)
        })?;
        counters.reserved += 1;
        *counters.scopes.entry(scope).or_default() += 1;
        Ok(true)
    }

    fn lock(&self) -> crate::Result<MutexGuard<'_, ProbeCounters>> {
        self.counters
            .lock()
            .map_err(|_| Error::new(ErrorKind::Internal, "money-flow probe state is poisoned"))
    }
}

pub(crate) struct ProbeOrder {
    total: usize,
    start: usize,
    step: usize,
    maximum: usize,
}

impl ProbeOrder {
    pub(crate) fn new(total: usize, start: usize, maximum: usize) -> Self {
        Self {
            total,
            start: if total == 0 { 0 } else { start % total },
            step: 0,
            maximum: maximum.min(total),
        }
    }
}

impl Iterator for ProbeOrder {
    type Item = usize;
    fn next(&mut self) -> Option<usize> {
        if self.step >= self.maximum {
            return None;
        }
        // Avoid overflowing start + step for generic callers with large lists.
        let index = if self.step >= self.total - self.start {
            self.step - (self.total - self.start)
        } else {
            self.start + self.step
        };
        self.step += 1;
        Some(index)
    }
}

/// Narrow callback boundary for legacy factories and custom result objects.
/// The source loop stays here; adapters own language objects and their lifetimes.
pub trait LegacyMoneyFlowSources {
    type Value;
    type Error;
    fn selected(&mut self) -> Result<Option<Self::Value>, Self::Error>;
    fn cursor(&mut self) -> Result<usize, Self::Error>;
    fn take(&mut self) -> Result<bool, Self::Error>;
    fn skip(&mut self, index: usize) -> Result<bool, Self::Error>;
    fn probe(&mut self, index: usize) -> Result<Option<Self::Value>, Self::Error>;
    fn advance(&mut self, cursor: usize) -> Result<(), Self::Error>;
}

pub fn legacy_money_flow_recover<S: LegacyMoneyFlowSources>(
    total: usize,
    sources: &mut S,
) -> Result<Option<S::Value>, S::Error> {
    if total == 0 {
        return Ok(None);
    }
    if let Some(value) = sources.selected()? {
        return Ok(Some(value));
    }
    let start = sources.cursor()? % total;
    for index in ProbeOrder::new(total, start, 3) {
        // Legacy budgets count loop entries, including skipped preferred hosts.
        // Exhaustion returns without advancing the next security's cursor.
        if !sources.take()? {
            return Ok(None);
        }
        if sources.skip(index)? {
            continue;
        }
        if let Some(value) = sources.probe(index)? {
            return Ok(Some(value));
        }
    }
    sources.advance(if start == total - 1 { 0 } else { start + 1 })?;
    Ok(None)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    struct Sources {
        budget: usize,
        cursor: usize,
        events: Vec<String>,
        found: Option<usize>,
        skip: Option<usize>,
    }
    impl LegacyMoneyFlowSources for Sources {
        type Value = usize;
        type Error = &'static str;
        fn selected(&mut self) -> Result<Option<usize>, Self::Error> {
            self.events.push("selected".into());
            Ok(None)
        }
        fn cursor(&mut self) -> Result<usize, Self::Error> {
            Ok(self.cursor)
        }
        fn take(&mut self) -> Result<bool, Self::Error> {
            self.events.push("take".into());
            if self.budget == 0 {
                return Ok(false);
            }
            self.budget -= 1;
            Ok(true)
        }
        fn skip(&mut self, index: usize) -> Result<bool, Self::Error> {
            Ok(self.skip == Some(index))
        }
        fn probe(&mut self, index: usize) -> Result<Option<usize>, Self::Error> {
            self.events.push(format!("probe:{index}"));
            Ok(self.found.filter(|found| *found == index))
        }
        fn advance(&mut self, cursor: usize) -> Result<(), Self::Error> {
            self.cursor = cursor;
            Ok(())
        }
    }

    #[test]
    fn skipped_sources_consume_budget_and_exhaustion_does_not_rotate() {
        let mut sources = Sources {
            budget: 2,
            cursor: 1,
            events: Vec::new(),
            found: None,
            skip: Some(1),
        };
        assert_eq!(legacy_money_flow_recover(4, &mut sources), Ok(None));
        assert_eq!(sources.cursor, 1);
        assert_eq!(
            sources.events,
            ["selected", "take", "take", "probe:2", "take"]
        );
    }

    #[test]
    fn full_empty_pass_rotates_but_success_preserves_cursor() {
        let mut sources = Sources {
            budget: 12,
            cursor: 3,
            events: Vec::new(),
            found: None,
            skip: None,
        };
        assert_eq!(legacy_money_flow_recover(4, &mut sources), Ok(None));
        assert_eq!(sources.cursor, 0);
        assert_eq!(
            sources.events,
            ["selected", "take", "probe:3", "take", "probe:0", "take", "probe:1"]
        );
        sources.found = Some(1);
        assert_eq!(legacy_money_flow_recover(4, &mut sources), Ok(Some(1)));
        assert_eq!(sources.cursor, 0);
    }

    #[test]
    fn rotation_wraps_without_duplicate_indices() {
        assert_eq!(ProbeOrder::new(5, 4, 3).collect::<Vec<_>>(), [4, 0, 1]);
        assert_eq!(
            ProbeOrder::new(2, usize::MAX, 3).collect::<Vec<_>>(),
            [1, 0]
        );
        assert!(ProbeOrder::new(0, 10, 3).next().is_none());
    }

    #[test]
    fn concurrent_reservations_preserve_code_and_batch_caps() {
        for duplicate in [false, true] {
            let state = ProbeState::new(24);
            std::thread::scope(|threads| {
                let mut workers = Vec::new();
                for index in 0..16 {
                    let state = &state;
                    workers.push(threads.spawn(move || {
                        let scope = if duplicate { 0 } else { index };
                        (0..4).filter(|_| state.take(scope).unwrap()).count()
                    }));
                }
                let reserved = workers
                    .into_iter()
                    .map(|worker| worker.join().unwrap())
                    .sum::<usize>();
                assert_eq!(reserved, if duplicate { 3 } else { 24 });
            });
            let counters = state.lock().unwrap();
            assert!(counters.scopes.values().all(|count| *count <= 3));
            assert_eq!(counters.reserved, if duplicate { 3 } else { 24 });
        }
    }

    #[test]
    fn shared_rotation_advances_only_for_nonempty_catalogs() {
        let state = ProbeState::new(3);
        assert!(state.order(0).unwrap().next().is_none());
        assert_eq!(state.order(3).unwrap().collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(state.order(3).unwrap().collect::<Vec<_>>(), [1, 2, 0]);
        assert!(state.order(0).unwrap().next().is_none());
        assert_eq!(state.order(3).unwrap().collect::<Vec<_>>(), [2, 0, 1]);
    }
}
