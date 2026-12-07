//! Side-pot construction for no-limit poker.

use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidePot {
    /// Chips in this pot layer.
    pub amount: i64,
    /// Players who have not folded and committed enough chips to contest this layer.
    pub eligible_player_ids: Vec<String>,
    /// A single-player unmatched layer is returned instead of being contested.
    pub is_return: bool,
    /// Player receiving an unmatched return layer.
    pub return_to_player_id: Option<String>,
}

impl SidePot {
    pub fn new(amount: i64, eligible_player_ids: Vec<String>) -> Self {
        Self {
            amount,
            eligible_player_ids,
            is_return: false,
            return_to_player_id: None,
        }
    }
}

/// Builds main and side pots by commitment tiers.
///
/// Folded players still contribute dead chips to every layer they reached, but they are never
/// eligible to win a contested pot. A layer with only one contributor is an uncalled amount and is
/// returned to that contributor.
pub fn build_side_pots(
    commitments: &HashMap<String, i64>,
    folded_player_ids: &HashSet<String>,
) -> Vec<SidePot> {
    let mut positive_commitments: Vec<(String, i64)> = commitments
        .iter()
        .filter(|(_, chips)| **chips > 0)
        .map(|(player_id, chips)| (player_id.clone(), *chips))
        .collect();
    if positive_commitments.is_empty() {
        return Vec::new();
    }

    positive_commitments.sort_unstable_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let tiers = positive_commitments
        .iter()
        .fold(Vec::<i64>::new(), |mut result, (_, chips)| {
            if result.last().copied() != Some(*chips) {
                result.push(*chips);
            }
            result
        });

    let mut previous_tier = 0;
    let mut side_pots = Vec::new();

    for tier in tiers {
        let layer_size = tier - previous_tier;
        if layer_size <= 0 {
            continue;
        }

        let contributors: Vec<String> = positive_commitments
            .iter()
            .filter(|(_, chips)| *chips >= tier)
            .map(|(player_id, _)| player_id.clone())
            .collect();
        if contributors.is_empty() {
            previous_tier = tier;
            continue;
        }

        if contributors.len() == 1 {
            side_pots.push(SidePot {
                amount: layer_size,
                eligible_player_ids: Vec::new(),
                is_return: true,
                return_to_player_id: Some(contributors[0].clone()),
            });
        } else {
            let amount = layer_size * contributors.len() as i64;
            let mut eligible: Vec<String> = contributors
                .into_iter()
                .filter(|player_id| !folded_player_ids.contains(player_id))
                .collect();
            eligible.sort_unstable();
            side_pots.push(SidePot::new(amount, eligible));
        }

        previous_tier = tier;
    }

    side_pots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_main_and_side_pots() {
        let commitments = HashMap::from([
            ("a".to_string(), 50),
            ("b".to_string(), 100),
            ("c".to_string(), 100),
        ]);
        let pots = build_side_pots(&commitments, &HashSet::new());

        assert_eq!(pots.len(), 2);
        assert_eq!(pots[0].amount, 150);
        assert_eq!(pots[0].eligible_player_ids, vec!["a", "b", "c"]);
        assert_eq!(pots[1].amount, 100);
        assert_eq!(pots[1].eligible_player_ids, vec!["b", "c"]);
    }

    #[test]
    fn returns_single_player_uncalled_overage() {
        let commitments = HashMap::from([
            ("a".to_string(), 100),
            ("b".to_string(), 300),
            ("c".to_string(), 500),
        ]);
        let pots = build_side_pots(&commitments, &HashSet::new());

        assert_eq!(pots.len(), 3);
        assert_eq!(
            pots[0],
            SidePot::new(300, vec!["a".to_string(), "b".to_string(), "c".to_string()])
        );
        assert_eq!(
            pots[1],
            SidePot::new(400, vec!["b".to_string(), "c".to_string()])
        );
        assert_eq!(pots[2].amount, 200);
        assert!(pots[2].is_return);
        assert_eq!(pots[2].return_to_player_id.as_deref(), Some("c"));
    }

    #[test]
    fn builds_multiple_all_in_tiers() {
        let commitments = HashMap::from([
            ("a".to_string(), 50),
            ("b".to_string(), 150),
            ("c".to_string(), 300),
            ("d".to_string(), 500),
        ]);
        let pots = build_side_pots(&commitments, &HashSet::new());

        assert_eq!(pots.len(), 4);
        assert_eq!(
            pots[0],
            SidePot::new(
                200,
                vec![
                    "a".to_string(),
                    "b".to_string(),
                    "c".to_string(),
                    "d".to_string()
                ]
            )
        );
        assert_eq!(
            pots[1],
            SidePot::new(300, vec!["b".to_string(), "c".to_string(), "d".to_string()])
        );
        assert_eq!(
            pots[2],
            SidePot::new(300, vec!["c".to_string(), "d".to_string()])
        );
        assert_eq!(pots[3].amount, 200);
        assert!(pots[3].is_return);
        assert_eq!(pots[3].return_to_player_id.as_deref(), Some("d"));
    }

    #[test]
    fn folded_players_add_dead_money_without_eligibility() {
        let commitments = HashMap::from([
            ("a".to_string(), 100),
            ("b".to_string(), 300),
            ("c".to_string(), 500),
            ("f".to_string(), 400),
        ]);
        let folded = HashSet::from(["f".to_string()]);
        let pots = build_side_pots(&commitments, &folded);

        assert_eq!(pots.len(), 4);
        assert_eq!(
            pots[0],
            SidePot::new(400, vec!["a".to_string(), "b".to_string(), "c".to_string()])
        );
        assert_eq!(
            pots[1],
            SidePot::new(600, vec!["b".to_string(), "c".to_string()])
        );
        assert_eq!(pots[2], SidePot::new(200, vec!["c".to_string()]));
        assert_eq!(pots[3].amount, 100);
        assert!(pots[3].is_return);
        assert_eq!(pots[3].return_to_player_id.as_deref(), Some("c"));
    }
}
