use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::splits::{SplitReport, Stage};

#[derive(Deserialize)]
#[serde(default)]
pub struct Options {
    pub baseline: usize,
    pub same_case: bool,
    pub pll_case: Option<String>,
    pub pll_execution: bool,
    pub pause_threshold_ms: u32,
    pub session_id: Option<Uuid>,
    pub all_sessions: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            baseline: 50,
            same_case: true,
            pll_case: None,
            pll_execution: true,
            pause_threshold_ms: 500,
            session_id: None,
            all_sessions: false,
        }
    }
}

#[derive(Clone, Copy, Serialize)]
pub struct StageTime {
    ns: i64,
    skipped: bool,
}

#[derive(Serialize)]
pub struct StatsSolve {
    pub id: String,
    pub session_id: String,
    pub created_at: String,
    pub duration_ns: i64,
    pub inspection_ns: Option<i64>,
    pub pll_case: Option<String>,
    pub pll_execution_ns: Option<i64>,
    pub stages: Option<[StageTime; 7]>,
    pub badges: Vec<&'static str>,
    pub cross_pause_ns: Option<i64>,
}

impl StatsSolve {
    pub fn add_splits(&mut self, report: &SplitReport) {
        if let Some((times, badges, pause)) = split_metrics(report, self.pll_case.as_deref()) {
            self.stages = Some(times);
            self.badges = badges;
            self.cross_pause_ns = pause;
        }
    }
}

pub fn split_metrics(
    report: &SplitReport,
    pll_case: Option<&str>,
) -> Option<([StageTime; 7], Vec<&'static str>, Option<i64>)> {
    let stage = |id| report.stages.iter().find(|split| split.stage == id);
    let cross = stage(Stage::Cross)?;
    let pair1 = stage(Stage::F2l1)?;
    let pair2 = stage(Stage::F2l2)?;
    let pair3 = stage(Stage::F2l3)?;
    let pair4 = stage(Stage::F2l4)?;
    let oll = stage(Stage::Oll)?;
    let pll = stage(Stage::Pll)?;
    let finish = stage(Stage::Auf)?;

    let cross_turn = cross.reached.move_index;
    let mut badges = Vec::new();
    if cross_turn.is_some() && pair1.reached.move_index == cross_turn {
        badges.push(if pair2.reached.move_index == cross_turn {
            "XXcross"
        } else {
            "Xcross"
        });
    }
    let cross_pause = cross_turn
        .is_some_and(|index| pair1.reached.move_index.is_some_and(|next| next > index))
        .then_some(pair1.transition_ns)
        .flatten();
    let oll_skip = oll.reached.move_index == pair4.reached.move_index;
    let pll_skip = pll_case == Some("Skip") || pll.skipped;
    if oll_skip {
        badges.push("OLL skip");
    }
    if pll_skip {
        badges.push("PLL skip");
    }
    let ordered = [cross, pair1, pair2, pair3, pair4, oll, pll];
    let mut times = ordered.map(|split| StageTime {
        ns: split.duration_ns,
        skipped: split.skipped,
    });
    times[5].skipped = oll_skip;
    times[6] = StageTime {
        ns: finish.reached.cumulative_ns - oll.reached.cumulative_ns,
        skipped: pll_skip,
    };
    Some((times, badges, cross_pause))
}

#[derive(Serialize)]
pub struct Comparison {
    current: StageTime,
    sample_count: usize,
    median_ns: Option<i64>,
    q1_ns: Option<i64>,
    q3_ns: Option<i64>,
}

#[derive(Serialize)]
pub struct Distribution {
    values: Vec<i64>,
    median_ns: Option<i64>,
    attempt_count: usize,
}

#[derive(Serialize)]
pub struct PlanningSample {
    created_at: String,
    inspection_ns: i64,
    cross_ns: i64,
    cross_and_pair_ns: i64,
}

#[derive(Serialize)]
pub struct PauseSample {
    created_at: String,
    pause_ns: i64,
}

#[derive(Serialize)]
pub struct Summary {
    recent_splits: Vec<StatsSolve>,
    comparison: Vec<Comparison>,
    compared_solve_id: Option<String>,
    compared_pll_case: Option<String>,
    pll_cases: Vec<String>,
    distribution: Distribution,
    planning: Vec<PlanningSample>,
    pauses: Vec<PauseSample>,
    pauses_under_threshold: usize,
    pause_threshold_ms: u32,
}

fn quantile(sorted: &[i64], quantile: f64) -> Option<i64> {
    let position = sorted.len().checked_sub(1)? as f64 * quantile;
    let low = position.floor() as usize;
    let high = position.ceil() as usize;
    Some(
        (sorted[low] as f64 + (sorted[high] - sorted[low]) as f64 * position.fract()).round()
            as i64,
    )
}

/// Input contains completed, non-DNF solves sorted newest first across sessions.
pub fn summarize(solves: Vec<StatsSolve>, options: Options) -> Summary {
    let latest = solves.iter().position(|solve| solve.stages.is_some());
    let comparison = latest.map_or_else(Vec::new, |latest| {
        let current = &solves[latest];
        let stages = current.stages.expect("selected a solve with splits");
        (0..stages.len())
            .map(|index| {
                let same_case = index == 6 && options.same_case;
                let limit = if same_case {
                    20
                } else {
                    options.baseline.clamp(30, 500)
                };
                let mut values: Vec<i64> = solves[latest + 1..]
                    .iter()
                    .filter_map(|solve| {
                        if same_case
                            && (current.pll_case.is_none() || solve.pll_case != current.pll_case)
                        {
                            return None;
                        }
                        let stage = solve.stages?[index];
                        (!stage.skipped).then_some(stage.ns)
                    })
                    .take(limit)
                    .collect();
                values.sort_unstable();
                Comparison {
                    current: stages[index],
                    sample_count: values.len(),
                    median_ns: quantile(&values, 0.5),
                    q1_ns: quantile(&values, 0.25),
                    q3_ns: quantile(&values, 0.75),
                }
            })
            .collect()
    });
    let matched: Vec<_> = solves
        .iter()
        .filter(|solve| {
            options
                .pll_case
                .as_ref()
                .is_none_or(|case| solve.pll_case.as_ref() == Some(case))
        })
        .collect();
    let values: Vec<i64> = matched
        .iter()
        .filter_map(|solve| {
            if options.pll_case.is_none() {
                Some(solve.duration_ns)
            } else if options.pll_execution {
                solve.pll_execution_ns.filter(|&execution| execution > 0)
            } else {
                Some(solve.stages?[6].ns)
            }
        })
        .collect();
    let mut sorted = values.clone();
    sorted.sort_unstable();
    let distribution = Distribution {
        values,
        median_ns: quantile(&sorted, 0.5),
        attempt_count: matched.len(),
    };
    let planning = solves
        .iter()
        .filter_map(|solve| {
            let stages = solve.stages?;
            if stages[0].skipped {
                return None;
            }
            Some(PlanningSample {
                created_at: solve.created_at.clone(),
                inspection_ns: solve.inspection_ns?,
                cross_ns: stages[0].ns,
                cross_and_pair_ns: stages[0].ns + stages[1].ns,
            })
        })
        .take(50)
        .collect();
    let pauses: Vec<_> = solves
        .iter()
        .filter_map(|solve| {
            Some(PauseSample {
                created_at: solve.created_at.clone(),
                pause_ns: solve.cross_pause_ns?,
            })
        })
        .take(50)
        .collect();
    let threshold = options.pause_threshold_ms.min(10_000);
    let pauses_under_threshold = pauses
        .iter()
        .filter(|sample| sample.pause_ns < i64::from(threshold) * 1_000_000)
        .count();
    let mut pll_cases: Vec<_> = solves
        .iter()
        .filter_map(|solve| solve.pll_case.as_ref())
        .filter(|&case| case != "Skip")
        .cloned()
        .collect();
    pll_cases.sort_unstable();
    pll_cases.dedup();
    Summary {
        comparison,
        compared_solve_id: latest.map(|index| solves[index].id.clone()),
        compared_pll_case: latest.and_then(|index| solves[index].pll_case.clone()),
        recent_splits: solves
            .into_iter()
            .filter(|solve| solve.stages.is_some())
            .take(30)
            .collect(),
        pll_cases,
        distribution,
        planning,
        pauses,
        pauses_under_threshold,
        pause_threshold_ms: threshold,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solve(index: i64) -> StatsSolve {
        let stage = StageTime {
            ns: index * 1_000_000,
            skipped: false,
        };
        let mut stages = [stage; 7];
        stages[0].skipped = index % 2 == 1;
        StatsSolve {
            id: index.to_string(),
            session_id: String::new(),
            created_at: String::new(),
            duration_ns: stage.ns * 7,
            inspection_ns: None,
            pll_case: Some(if index % 3 == 0 { "T-perm" } else { "H-perm" }.into()),
            pll_execution_ns: Some(stage.ns),
            stages: Some(stages),
            badges: vec![],
            cross_pause_ns: None,
        }
    }

    #[test]
    fn fills_each_baseline_with_previous_eligible_samples() {
        let mut current = solve(0);
        current.stages.as_mut().unwrap()[0].ns = 999_000_000;
        let solves = std::iter::once(current)
            .chain((1..=130).map(solve))
            .collect();
        let stats = summarize(
            solves,
            Options {
                same_case: true,
                ..Default::default()
            },
        );
        assert_eq!(stats.compared_solve_id.as_deref(), Some("0"));
        assert_eq!(stats.recent_splits.len(), 30);
        assert_eq!(stats.comparison[0].sample_count, 50);
        assert_eq!(stats.comparison[0].median_ns, Some(51_000_000));
        assert_eq!(stats.comparison[1].median_ns, Some(25_500_000));
        assert_eq!(stats.comparison[6].sample_count, 20);
        assert_eq!(stats.comparison[6].median_ns, Some(31_500_000));
    }

    #[test]
    fn missing_inspection_only_excludes_the_inspection_sample() {
        let mut with_inspection = solve(2);
        with_inspection.inspection_ns = Some(0);
        let mut without = solve(4);
        without.cross_pause_ns = Some(199_000_000);
        let stats = summarize(vec![without, with_inspection], Options::default());
        assert_eq!(stats.distribution.values.len(), 2);
        assert_eq!(stats.recent_splits.len(), 2);
        assert_eq!(stats.comparison[0].sample_count, 1);
        assert_eq!(stats.planning.len(), 1);
        assert_eq!(stats.planning[0].inspection_ns, 0);
        assert_eq!(stats.pauses.len(), 1);
        assert_eq!(stats.pauses_under_threshold, 1);
    }
}
