use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::splits::{
    CaseReference, OLL_CASE_COUNT, SplitReport, Stage, oll_case_references, pll_case_references,
};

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
    move_count: Option<i64>,
}

#[derive(Serialize)]
pub struct StatsSolve {
    pub id: String,
    pub session_id: String,
    pub created_at: String,
    pub duration_ns: i64,
    pub inspection_ns: Option<i64>,
    pub move_count: Option<i64>,
    pub pll_case: Option<String>,
    pub pll_execution_ns: Option<i64>,
    pub oll_case: Option<u8>,
    pub stages: Option<[StageTime; 7]>,
    pub badges: Vec<&'static str>,
    pub cross_pause_ns: Option<i64>,
}

impl StatsSolve {
    pub fn add_splits(&mut self, report: &SplitReport, counts: Option<[i64; 7]>) {
        if let Some((times, badges, pause)) =
            split_metrics(report, self.pll_case.as_deref(), counts)
        {
            self.stages = Some(times);
            self.badges = badges;
            self.cross_pause_ns = pause;
        }
    }
}

pub fn split_metrics(
    report: &SplitReport,
    pll_case: Option<&str>,
    counts: Option<[i64; 7]>,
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
    let mut times = std::array::from_fn(|index| StageTime {
        ns: ordered[index].duration_ns,
        skipped: ordered[index].skipped,
        move_count: counts.map(|moves| moves[index]),
    });
    times[5].skipped = oll_skip;
    times[6] = StageTime {
        ns: finish.reached.cumulative_ns - oll.reached.cumulative_ns,
        skipped: pll_skip,
        move_count: counts.map(|moves| moves[6]),
    };
    Some((times, badges, cross_pause))
}

#[derive(Clone, Serialize)]
pub struct Comparison {
    stage: &'static str,
    current: StageTime,
    sample_count: usize,
    median_ns: Option<i64>,
    q1_ns: Option<i64>,
    q3_ns: Option<i64>,
    median_move_count: Option<f64>,
}

#[derive(Serialize)]
pub struct SolveComparison {
    id: String,
    created_at: String,
    duration_ns: i64,
    move_count: Option<i64>,
    inspection_ns: Option<i64>,
    ao5_ns: Option<i64>,
    ao12_ns: Option<i64>,
    pll_case: Option<String>,
    oll_case: Option<u8>,
    comparison: Vec<Comparison>,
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
struct CaseFrequency {
    case_name: String,
    count: usize,
    #[serde(flatten)]
    reference: CaseReference,
}

#[derive(Serialize)]
pub struct Summary {
    last_solve_ns: Option<i64>,
    ao5_ns: Option<i64>,
    ao12_ns: Option<i64>,
    recent_splits: Vec<StatsSolve>,
    recent_split_median_ns: Option<i64>,
    recent_solves: Vec<SolveComparison>,
    comparison: Vec<Comparison>,
    compared_solve_id: Option<String>,
    compared_pll_case: Option<String>,
    pll_cases: Vec<String>,
    pll_distribution: Vec<CaseFrequency>,
    oll_distribution: Vec<CaseFrequency>,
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

pub fn average_window(values: &[i64]) -> i64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let trimmed = if sorted.len() >= 3 {
        &sorted[1..sorted.len() - 1]
    } else {
        &sorted[..]
    };
    trimmed.iter().sum::<i64>() / trimmed.len() as i64
}

fn comparison(stage: &'static str, current: StageTime, samples: Vec<StageTime>) -> Comparison {
    let mut values: Vec<_> = samples.iter().map(|sample| sample.ns).collect();
    let mut moves: Vec<_> = samples
        .iter()
        .filter_map(|sample| sample.move_count)
        .collect();
    values.sort_unstable();
    moves.sort_unstable();
    Comparison {
        stage,
        current,
        sample_count: values.len(),
        median_ns: quantile(&values, 0.5),
        q1_ns: quantile(&values, 0.25),
        q3_ns: quantile(&values, 0.75),
        median_move_count: moves
            .get(moves.len() / 2)
            .map(|&upper| (upper as f64 + moves[(moves.len() - 1) / 2] as f64) / 2.0),
    }
}

fn compare_solve(
    current: &StatsSolve,
    earlier: &[StatsSolve],
    options: &Options,
) -> Vec<Comparison> {
    const STAGE_NAMES: [&str; 7] = ["cross", "f2l1", "f2l2", "f2l3", "f2l4", "oll", "pll"];
    let window = options.baseline.clamp(30, 500);
    let mut rows = Vec::new();
    if let Some(stages) = current.stages {
        for (index, (name, stage)) in STAGE_NAMES.into_iter().zip(stages).enumerate() {
            let same_case = index == 6 && options.same_case;
            let limit = if same_case { 20 } else { window };
            let samples = earlier
                .iter()
                .filter_map(|solve| {
                    if same_case
                        && (current.pll_case.is_none() || solve.pll_case != current.pll_case)
                    {
                        return None;
                    }
                    let stage = solve.stages?[index];
                    (!stage.skipped).then_some(stage)
                })
                .take(limit)
                .collect();
            rows.push(comparison(name, stage, samples));
        }
    }
    let total = |solve: &StatsSolve| StageTime {
        ns: solve.duration_ns,
        skipped: false,
        move_count: solve.move_count,
    };
    rows.push(comparison(
        "total",
        total(current),
        earlier.iter().take(window).map(total).collect(),
    ));
    rows
}

/// Input contains completed, non-DNF solves sorted newest first across sessions.
pub fn summarize(solves: Vec<StatsSolve>, options: Options) -> Summary {
    let recent_solves: Vec<_> = solves
        .iter()
        .take(12)
        .enumerate()
        .map(|(index, solve)| {
            let average = |size| {
                solves.get(index..index + size).map(|window| {
                    let values: Vec<_> = window.iter().map(|solve| solve.duration_ns).collect();
                    average_window(&values)
                })
            };
            SolveComparison {
                id: solve.id.clone(),
                created_at: solve.created_at.clone(),
                duration_ns: solve.duration_ns,
                move_count: solve.move_count,
                inspection_ns: solve.inspection_ns,
                ao5_ns: average(5),
                ao12_ns: average(12),
                pll_case: solve.pll_case.clone(),
                oll_case: solve.oll_case,
                comparison: compare_solve(solve, &solves[index + 1..], &options),
            }
        })
        .collect();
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
    let mut pll_counts = std::collections::HashMap::new();
    for name in solves.iter().filter_map(|solve| solve.pll_case.as_deref()) {
        *pll_counts.entry(name).or_default() += 1;
    }
    let pll_distribution = pll_case_references()
        .map(|(case_name, reference)| CaseFrequency {
            case_name: case_name.into(),
            count: pll_counts.get(case_name).copied().unwrap_or_default(),
            reference,
        })
        .collect();
    let mut oll_counts = [0; OLL_CASE_COUNT];
    for number in solves.iter().filter_map(|solve| solve.oll_case) {
        if let Some(count) = oll_counts.get_mut(usize::from(number)) {
            *count += 1;
        }
    }
    let oll_distribution = oll_case_references()
        .zip(oll_counts)
        .enumerate()
        .map(|(number, (reference, count))| CaseFrequency {
            case_name: if number == 0 {
                "Skip".into()
            } else {
                format!("OLL {number}")
            },
            count,
            reference,
        })
        .collect();
    let recent_split_median_ns = {
        let mut values: Vec<_> = solves
            .iter()
            .filter(|solve| solve.stages.is_some())
            .take(30)
            .map(|solve| solve.duration_ns)
            .collect();
        values.sort_unstable();
        quantile(&values, 0.5)
    };
    let latest = recent_solves.first();
    Summary {
        last_solve_ns: latest.map(|solve| solve.duration_ns),
        ao5_ns: latest.and_then(|solve| solve.ao5_ns),
        ao12_ns: latest.and_then(|solve| solve.ao12_ns),
        comparison: latest
            .map(|solve| solve.comparison.clone())
            .unwrap_or_default(),
        compared_solve_id: latest.map(|solve| solve.id.clone()),
        compared_pll_case: latest.and_then(|solve| solve.pll_case.clone()),
        recent_solves,
        recent_splits: solves
            .into_iter()
            .filter(|solve| solve.stages.is_some())
            .take(30)
            .collect(),
        recent_split_median_ns,
        pll_cases,
        pll_distribution,
        oll_distribution,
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
            move_count: Some(index),
        };
        let mut stages = [stage; 7];
        stages[0].skipped = index % 2 == 1;
        StatsSolve {
            id: index.to_string(),
            session_id: String::new(),
            created_at: String::new(),
            duration_ns: stage.ns * 7,
            inspection_ns: None,
            move_count: Some(index * 7),
            pll_case: Some(if index % 3 == 0 { "T-perm" } else { "H-perm" }.into()),
            pll_execution_ns: Some(stage.ns),
            oll_case: None,
            stages: Some(stages),
            badges: vec![],
            cross_pause_ns: None,
        }
    }

    #[test]
    fn pll_distribution_counts_all_classified_solves_including_skips() {
        let mut skip = solve(1);
        skip.pll_case = Some("Skip".into());
        let mut unknown = solve(2);
        unknown.pll_case = None;
        let summary = summarize(
            vec![skip, unknown, solve(3), solve(6)],
            Options {
                pll_case: Some("H-perm".into()),
                ..Default::default()
            },
        );
        let counts: std::collections::HashMap<_, _> = summary
            .pll_distribution
            .iter()
            .map(|case| (case.case_name.as_str(), case.count))
            .collect();
        assert_eq!(counts.len(), 22);
        assert_eq!(counts["Skip"], 1);
        assert_eq!(counts["T-perm"], 2);
        assert_eq!(counts["H-perm"], 0);
        assert_eq!(counts.values().sum::<usize>(), 3);
        let expected = summary
            .pll_distribution
            .iter()
            .map(|case| (case.case_name.as_str(), case.reference.expected_probability))
            .collect::<std::collections::HashMap<_, _>>();
        assert_eq!(expected["T-perm"], 1.0 / 18.0);
        assert_eq!(expected["Z-perm"], 1.0 / 36.0);
        assert_eq!(expected["Na-perm"], 1.0 / 72.0);
        assert_eq!(expected["Skip"], 1.0 / 72.0);
        assert!((expected.values().sum::<f64>() - 1.0).abs() < 1e-12);
        assert!(
            summary
                .pll_distribution
                .iter()
                .all(|case| case.reference.diagram.len() == 13)
        );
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
        assert_eq!(stats.comparison[7].stage, "total");
        assert_eq!(stats.comparison[7].median_ns, Some(178_500_000));
    }

    #[test]
    fn latest_manual_solve_keeps_total_comparison_and_rolling_averages() {
        let mut latest = solve(20);
        latest.stages = None;
        latest.pll_case = None;
        latest.move_count = None;
        let solves = std::iter::once(latest).chain((1..=12).map(solve)).collect();
        let stats = summarize(solves, Options::default());
        assert_eq!(stats.last_solve_ns, Some(140_000_000));
        assert_eq!(stats.comparison.len(), 1);
        assert_eq!(stats.comparison[0].stage, "total");
        assert_eq!(stats.comparison[0].sample_count, 12);
        assert_eq!(stats.comparison[0].median_ns, Some(45_500_000));
        assert_eq!(stats.ao5_ns, Some(21_000_000));
        assert_eq!(stats.ao12_ns, Some(45_500_000));
        assert_eq!(stats.recent_split_median_ns, Some(45_500_000));
    }

    #[test]
    fn older_solve_uses_its_own_averages_and_prior_time_and_move_samples() {
        let mut selected = solve(14);
        selected.inspection_ns = Some(0);
        let stats = summarize(
            [solve(700), selected]
                .into_iter()
                .chain((1..=12).rev().map(solve))
                .collect(),
            Options::default(),
        );
        assert_eq!(stats.recent_solves.len(), 12);
        let selected = &stats.recent_solves[1];
        assert_eq!(selected.id, "14");
        assert_eq!(selected.inspection_ns, Some(0));
        assert_eq!(selected.move_count, Some(98));
        assert_eq!(selected.ao5_ns, Some(77_000_000));
        assert_eq!(selected.ao12_ns, Some(52_500_000));
        let total = selected.comparison.last().unwrap();
        assert_eq!(total.sample_count, 12);
        assert_eq!(total.median_ns, Some(45_500_000));
        assert_eq!(total.median_move_count, Some(45.5));
        let cross = &selected.comparison[0];
        assert_eq!(cross.current.move_count, Some(14));
        assert_eq!(cross.median_move_count, Some(7.0));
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
