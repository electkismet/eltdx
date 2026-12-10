//! Required statistics evidence shared by daily capital and shortline helpers.
use std::collections::HashMap;
use std::sync::Arc;

use super::cache::{CachedSource, StatsCacheKey};
use super::service::HelperService;
use crate::calendar::CalendarService;
use crate::operation::OperationContext;
use crate::services::ResourceService;
use crate::types::{CalendarQuery, CalendarSnapshot, StatsQuery, StatsResource, TradingDate};
use crate::{Error, ErrorKind, Result, TimeoutPhase};

/// Count absent dates in the denominator and resolve frequency ties by date.
/// Python supplies strings; the strict SDK supplies validated TradingDate.
pub fn dominant_date<T, E>(
    dates: impl IntoIterator<Item = std::result::Result<Option<T>, E>>,
    mut boundary: impl FnMut() -> std::result::Result<(), E>,
    overflow: impl Fn() -> E,
) -> std::result::Result<(Option<T>, usize, usize), E>
where
    T: Eq + std::hash::Hash + Ord,
{
    let mut counts = HashMap::<T, usize>::new();
    let mut total = 0_usize;
    for date in dates {
        boundary()?;
        total = total.checked_add(1).ok_or_else(&overflow)?;
        if let Some(date) = date? {
            if !counts.contains_key(&date) {
                counts.try_reserve(1).map_err(|_| overflow())?;
            }
            let count = counts.entry(date).or_default();
            *count = count.checked_add(1).ok_or_else(&overflow)?;
        }
    }
    let result = counts
        .into_iter()
        .max_by(|(left, n), (right, m)| n.cmp(m).then_with(|| left.cmp(right)));
    Ok(match result {
        Some((date, count)) => (Some(date), count, total),
        None => (None, 0, total),
    })
}

pub fn stat_date_alignment<T: Eq>(
    date: Option<&T>,
    target: &T,
    previous: &T,
) -> crate::StatsAlignment {
    match date {
        None => crate::StatsAlignment::RowMissing,
        Some(date) if date == target => crate::StatsAlignment::SameDay,
        Some(date) if date == previous => crate::StatsAlignment::PreviousTradingDay,
        Some(_) => crate::StatsAlignment::DateUnaligned,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stat2Column {
    Amount,
    Seal,
    PreviousAmount,
    PreviousSeal,
    Previous2Seal,
    OpenAmount,
    OpenVolume,
    PreviousOpenAmount,
    PreviousOpenVolume,
}

/// Output order is prior amount, prior seal, two-days-ago seal, prior open
/// volume and prior open amount. The previous-day resource remaps current data.
pub fn stat2_columns(previous: bool) -> [Stat2Column; 5] {
    use Stat2Column::*;
    if previous {
        [Amount, Seal, PreviousSeal, OpenVolume, OpenAmount]
    } else {
        [
            PreviousAmount,
            PreviousSeal,
            Previous2Seal,
            PreviousOpenVolume,
            PreviousOpenAmount,
        ]
    }
}

impl HelperService {
    pub(super) fn calendar_in_context(
        &self,
        context: &OperationContext,
    ) -> Result<Arc<CalendarSnapshot>> {
        CalendarService::new(
            self.executor.clone(),
            self.engine.clone(),
            self.config.clone(),
            self.namespace.clone(),
        )
        .load_in_context(context, &CalendarQuery::new(), false)
    }

    pub(super) fn previous_in_calendar(
        &self,
        snapshot: &CalendarSnapshot,
        target: TradingDate,
    ) -> Result<TradingDate> {
        snapshot.require_coverage(target)?;
        let index = snapshot.days().partition_point(|date| *date < target);
        index
            .checked_sub(1)
            .and_then(|index| snapshot.days().get(index))
            .copied()
            .ok_or_else(|| {
                Error::new(
                    ErrorKind::MetadataUnavailable,
                    "calendar has no observed previous trading day",
                )
                .with_context("target", format!("{target}"))
            })
    }

    /// Only a successfully date-validated resource can be reused. A refresh
    /// failure remains an error; an older cache is not silently marked fresh.
    pub(super) fn aligned_stats_in_context(
        &self,
        context: &OperationContext,
        query: &StatsQuery,
        refresh: bool,
        target: TradingDate,
        previous: TradingDate,
    ) -> Result<(Arc<StatsResource>, TradingDate, bool)> {
        query.validate()?;
        context.check_boundary(TimeoutPhase::Admission)?;
        let key = StatsCacheKey {
            query: query.clone(),
            target,
            previous,
        };
        let stamp = self.cache_stamp(context, None)?;
        let cache = context.owner().helpers();
        let (generation, hit) = cache.stats(&key, stamp)?;
        if !refresh {
            if let Some(hit) = hit {
                let resource = hit.result?;
                let date = validate_dates(&resource, target, previous, || {
                    context.check_boundary(TimeoutPhase::Aggregate)
                })?;
                return Ok((resource, date, false));
            }
        }
        let service = ResourceService::new(
            self.executor.clone(),
            self.engine.clone(),
            self.config.clone(),
        );
        let resource = Arc::new(service.read_stats_in_context(context, query)?);
        let date = validate_dates(&resource, target, previous, || {
            context.check_boundary(TimeoutPhase::Aggregate)
        })?;
        context.check_boundary(TimeoutPhase::Aggregate)?;
        cache.publish_stats(
            generation,
            key,
            CachedSource::new(Ok(resource.clone()), stamp, true)?,
        )?;
        Ok((resource, date, true))
    }
}

pub(super) fn validate_dates(
    resource: &StatsResource,
    target: TradingDate,
    previous: TradingDate,
    mut boundary: impl FnMut() -> Result<()>,
) -> Result<TradingDate> {
    let stat_dates: Vec<_> = resource
        .stat()
        .iter()
        .filter(|row| row.diagnostic().is_none())
        .map(|row| row.stats_date())
        .collect();
    let stat2_dates: Vec<_> = resource
        .stat2()
        .iter()
        .filter(|row| row.diagnostic().is_none())
        .map(|row| row.stats_date())
        .collect();
    let stat = main_date(
        (if stat_dates.is_empty() {
            &stat2_dates
        } else {
            &stat_dates
        })
        .iter()
        .copied(),
        "tdxstat.cfg",
        &mut boundary,
    )?;
    let stat2 = main_date(
        (if stat2_dates.is_empty() {
            &stat_dates
        } else {
            &stat2_dates
        })
        .iter()
        .copied(),
        "tdxstat2.cfg",
        &mut boundary,
    )?;
    if stat != stat2 {
        return Err(
            format_error("the two statistics files have different main dates")
                .with_context("stat_date", format!("{stat}"))
                .with_context("stat2_date", format!("{stat2}")),
        );
    }
    if stat != target && stat != previous {
        return Err(
            date_error("statistics main date is neither target nor previous trading day")
                .with_context("stats_date", format!("{stat}"))
                .with_context("target", format!("{target}"))
                .with_context("previous", format!("{previous}")),
        );
    }
    boundary()?;
    Ok(stat)
}

fn main_date(
    dates: impl Iterator<Item = Option<TradingDate>>,
    member: &str,
    boundary: &mut impl FnMut() -> Result<()>,
) -> Result<TradingDate> {
    let (date, count, total) = dominant_date(dates.map(Ok), &mut *boundary, || {
        Error::new(
            ErrorKind::LimitExceeded,
            "statistics row count exceeds available capacity",
        )
    })?;
    let date = date.ok_or_else(|| {
        format_error("statistics file has no valid dated rows").with_context("member", member)
    })?;
    // Inclusive 95%, checked with integer arithmetic: invalid/missing dates
    // remain in the denominator rather than artificially improving coverage.
    if (count as u128) * 100 < (total as u128) * 95 {
        return Err(
            format_error("statistics main-date coverage is below 95 percent")
                .with_context("member", member)
                .with_context("main_count", format!("{count}"))
                .with_context("row_count", format!("{total}")),
        );
    }
    boundary()?;
    Ok(date)
}
fn format_error(message: &str) -> Error {
    Error::new(ErrorKind::ResourceFormat, message).with_context("domain", "statistics")
}
fn date_error(message: &str) -> Error {
    format_error(message).with_context("code", "stats_date_mismatch")
}

#[cfg(test)]
mod source_cases {
    use super::*;
    #[test]
    fn dominant_ties_choose_later_and_missing_counts_toward_total() {
        let values = [
            Ok::<_, ()>(Some("20240603")),
            Ok(Some("20240531")),
            Ok(None),
        ];
        assert_eq!(
            dominant_date(values, || Ok(()), || ()).unwrap(),
            (Some("20240603"), 1, 3)
        );
    }
    #[test]
    fn stat2_field_remap_is_explicit_for_same_and_previous_session() {
        use Stat2Column::*;
        assert_eq!(
            stat2_columns(false),
            [
                PreviousAmount,
                PreviousSeal,
                Previous2Seal,
                PreviousOpenVolume,
                PreviousOpenAmount
            ]
        );
        assert_eq!(
            stat2_columns(true),
            [Amount, Seal, PreviousSeal, OpenVolume, OpenAmount]
        );
        assert_eq!(
            stat_date_alignment(Some(&3), &3, &2),
            crate::StatsAlignment::SameDay
        );
        assert_eq!(
            stat_date_alignment(Some(&2), &3, &2),
            crate::StatsAlignment::PreviousTradingDay
        );
        assert_eq!(
            stat_date_alignment(Some(&1), &3, &2),
            crate::StatsAlignment::DateUnaligned
        );
        assert_eq!(
            stat_date_alignment(None, &3, &2),
            crate::StatsAlignment::RowMissing
        );
    }
    #[test]
    fn main_date_requires_inclusive_95_percent_in_each_file_and_counts_undated_rows() {
        let day = TradingDate::new(2026, 11, 16).unwrap();
        let good = std::iter::repeat_n(Some(day), 19).chain(std::iter::once(None));
        assert_eq!(main_date(good, "test", &mut || Ok(())).unwrap(), day);
        let bad = std::iter::repeat_n(Some(day), 18).chain(std::iter::repeat_n(None, 2));
        assert_eq!(
            main_date(bad, "test", &mut || Ok(())).unwrap_err().kind(),
            ErrorKind::ResourceFormat
        );
        assert_eq!(
            main_date([None, None].into_iter(), "test", &mut || Ok(()))
                .unwrap_err()
                .kind(),
            ErrorKind::ResourceFormat
        );
        assert_eq!(
            main_date([Some(day)].into_iter(), "test", &mut || Err(Error::new(
                ErrorKind::Cancelled,
                "stop"
            )))
            .unwrap_err()
            .kind(),
            ErrorKind::Cancelled
        );
    }
}
