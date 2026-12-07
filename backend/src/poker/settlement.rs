//! Documentation comment.

use crate::{
    money::{format_chip_map, format_chips},
    poker::{
        cards::Card,
        hand_evaluator::{evaluate_hand, HandValue},
        pot::SidePot,
    },
};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PlayerShowdown {
    /// Documentation comment.
    pub player_id: String,
    /// Documentation comment.
    pub display_name: String,
    /// Documentation comment.
    pub seat_no: usize,
    /// Documentation comment.
    pub hole_cards: Vec<Card>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SettlementWinner {
    /// Documentation comment.
    pub player_id: String,
    /// Documentation comment.
    pub display_name: String,
    /// Documentation comment.
    pub seat_no: usize,
    /// Documentation comment.
    pub hole_cards: Vec<Card>,
    /// Documentation comment.
    pub best_cards: Vec<Card>,
    /// Documentation comment.
    pub hand_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PotAward {
    /// Documentation comment.
    pub amount: i64,
    /// Documentation comment.
    pub winner_ids: Vec<String>,
    /// Documentation comment.
    pub payouts: HashMap<String, i64>,
    /// Documentation comment.
    pub hand_name: Option<String>,
    /// Documentation comment.
    pub winning_cards: Vec<Card>,
    /// Documentation comment.
    pub is_return: bool,
    pub rake_amount: i64,
    pub distributable_amount: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SettlementResult {
    /// Documentation comment.
    pub board: Vec<Card>,
    /// Documentation comment.
    pub awards: Vec<PotAward>,
    /// Documentation comment.
    pub payouts: HashMap<String, i64>,
    /// Documentation comment.
    pub winners: Vec<SettlementWinner>,
    pub total_rake: i64,
}

/// 抽水配置使用基点保存，500 表示 5%。金额全部使用整数积分并向下取整。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RakeConfig {
    pub enabled: bool,
    pub rate_bps: i64,
    pub min_amount: i64,
    pub max_amount: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RakeBreakdown {
    pub pot_amount: i64,
    pub rake_amount: i64,
    pub distributable_amount: i64,
}

pub fn validate_settlement_amounts(settlement: &SettlementResult) -> Result<(), String> {
    let pot_total: i64 = settlement.awards.iter().map(|award| award.amount).sum();
    let awarded_total: i64 = settlement.payouts.values().sum();
    let expected_total = awarded_total.saturating_add(settlement.total_rake);
    if pot_total != expected_total {
        return Err(format!(
            "settlement amount mismatch: pots={pot_total}, payouts={awarded_total}, rake={}, expected={expected_total}",
            settlement.total_rake
        ));
    }
    for award in &settlement.awards {
        let award_payouts: i64 = award.payouts.values().sum();
        if award.amount != award_payouts.saturating_add(award.rake_amount)
            || award.distributable_amount != award_payouts
        {
            return Err(format!(
                "pot award mismatch: amount={}, payouts={}, rake={}, distributable={}",
                award.amount, award_payouts, award.rake_amount, award.distributable_amount
            ));
        }
    }
    Ok(())
}

pub fn calculate_rake(pot_amount: i64, config: RakeConfig) -> RakeBreakdown {
    let pot_amount = pot_amount.max(0);
    let rake_amount = if config.enabled && pot_amount > 0 {
        let calculated = pot_amount.saturating_mul(config.rate_bps.clamp(0, 10_000)) / 10_000;
        calculated
            .max(config.min_amount.max(0))
            .min(config.max_amount.max(0))
            .min(pot_amount)
    } else {
        0
    };
    RakeBreakdown {
        pot_amount,
        rake_amount,
        distributable_amount: pot_amount - rake_amount,
    }
}

pub fn allocate_rake_by_pot(side_pots: &[SidePot], config: RakeConfig) -> Vec<i64> {
    let total: i128 = side_pots.iter().filter(|pot| !pot.is_return).map(|pot| pot.amount as i128).sum();
    let mut allocated = vec![0; side_pots.len()];
    if total <= 0 {
        return allocated;
    }
    let rake = calculate_rake(total.min(i64::MAX as i128) as i64, config).rake_amount as i128;
    let mut remainders = Vec::new();
    let mut assigned = 0;
    for (index, pot) in side_pots.iter().enumerate() {
        if pot.is_return {
            continue;
        }
        let numerator = rake * pot.amount as i128;
        allocated[index] = (numerator / total) as i64;
        assigned += numerator / total;
        remainders.push((numerator % total, index));
    }
    remainders.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    for (_, index) in remainders.into_iter().take((rake - assigned) as usize) {
        allocated[index] += 1;
    }
    allocated
}

pub fn settlement_snapshot_value(settlement: &SettlementResult) -> serde_json::Value {
    serde_json::json!({
        "board": settlement.board.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "awards": settlement.awards.iter().map(|award| serde_json::json!({
            "amount": award.amount,
            "amount_display": format_chips(award.amount),
            "winner_ids": award.winner_ids,
            "payouts": award.payouts,
            "payouts_display": format_chip_map(&award.payouts),
            "hand_name": award.hand_name,
            "winning_cards": award.winning_cards.iter().map(ToString::to_string).collect::<Vec<_>>(),
                "is_return": award.is_return,
                "rake_amount": award.rake_amount,
                "rake_amount_display": format_chips(award.rake_amount),
                "distributable_amount": award.distributable_amount,
                "distributable_amount_display": format_chips(award.distributable_amount),
            })).collect::<Vec<_>>(),
        "payouts": settlement.payouts,
        "payouts_display": format_chip_map(&settlement.payouts),
        "total_rake": settlement.total_rake,
        "total_rake_display": format_chips(settlement.total_rake),
        "winners": settlement.winners.iter().map(|winner| serde_json::json!({
            "player_id": winner.player_id,
            "display_name": winner.display_name,
            "seat_no": winner.seat_no,
            "hole_cards": winner.hole_cards.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "best_cards": winner.best_cards.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "hand_name": winner.hand_name,
        })).collect::<Vec<_>>(),
    })
}

/// Documentation comment.
pub fn settle_showdown(
    board: &[Card],
    players: &[PlayerShowdown],
    side_pots: &[SidePot],
    button_seat: Option<usize>,
) -> Result<SettlementResult, String> {
    settle_showdown_with_rake(
        board,
        players,
        side_pots,
        button_seat,
        RakeConfig {
            enabled: false,
            rate_bps: 0,
            min_amount: 0,
            max_amount: i64::MAX,
        },
    )
}

pub fn settle_showdown_with_rake(
    board: &[Card],
    players: &[PlayerShowdown],
    side_pots: &[SidePot],
    button_seat: Option<usize>,
    rake_config: RakeConfig,
) -> Result<SettlementResult, String> {
    let player_map: HashMap<String, PlayerShowdown> = players
        .iter()
        .cloned()
        .map(|player| (player.player_id.clone(), player))
        .collect();

    let mut hand_values: HashMap<String, HandValue> = HashMap::new();
    for player in players {
        let mut all_cards = player.hole_cards.clone();
        all_cards.extend_from_slice(board);
        hand_values.insert(player.player_id.clone(), evaluate_hand(&all_cards)?);
    }

    let mut total_payouts: HashMap<String, i64> = players
        .iter()
        .map(|player| (player.player_id.clone(), 0))
        .collect();
    let mut awards = Vec::new();
    let mut winners: HashMap<String, SettlementWinner> = HashMap::new();
    let mut total_rake = 0;

    let pot_rakes = allocate_rake_by_pot(side_pots, rake_config);
    for (pot, rake_amount) in side_pots.iter().zip(pot_rakes) {
        if pot.is_return {
            let Some(return_to_player_id) = &pot.return_to_player_id else {
                return Err("return pot requires return_to_player_id".to_string());
            };
            *total_payouts
                .entry(return_to_player_id.clone())
                .or_insert(0) += pot.amount;
            awards.push(PotAward {
                amount: pot.amount,
                winner_ids: vec![return_to_player_id.clone()],
                payouts: HashMap::from([(return_to_player_id.clone(), pot.amount)]),
                hand_name: None,
                winning_cards: Vec::new(),
                is_return: true,
                rake_amount: 0,
                distributable_amount: pot.amount,
            });
            continue;
        }

        let eligible_ids: Vec<String> = pot
            .eligible_player_ids
            .iter()
            .filter(|player_id| player_map.contains_key(*player_id))
            .cloned()
            .collect();

        if eligible_ids.is_empty() {
            return Err("contested pot has no eligible player".to_string());
        }
        let distributable_amount = pot.amount - rake_amount;
        total_rake += rake_amount;

        let best_value = eligible_ids
            .iter()
            .map(|player_id| hand_values.get(player_id).expect("hand value exists"))
            .max()
            .cloned()
            .ok_or_else(|| "missing hand value".to_string())?;
        let winner_ids: Vec<String> = eligible_ids
            .iter()
            .filter(|player_id| hand_values.get(*player_id).unwrap() == &best_value)
            .cloned()
            .collect();

        let payouts = split_amount_by_seat_order(
            distributable_amount,
            &winner_ids,
            &player_map,
            button_seat,
        );
        for (player_id, chips) in &payouts {
            *total_payouts.entry(player_id.clone()).or_insert(0) += *chips;
        }

        for player_id in &winner_ids {
            if let Some(player) = player_map.get(player_id) {
                let winner_value = hand_values
                    .get(player_id)
                    .expect("winner hand value exists");
                winners
                    .entry(player_id.clone())
                    .or_insert_with(|| SettlementWinner {
                        player_id: player.player_id.clone(),
                        display_name: player.display_name.clone(),
                        seat_no: player.seat_no,
                        hole_cards: player.hole_cards.clone(),
                        best_cards: winner_value.best_cards.clone(),
                        hand_name: winner_value.name.clone(),
                    });
            }
        }

        awards.push(PotAward {
            amount: pot.amount,
            winner_ids,
            payouts,
            hand_name: Some(best_value.name.clone()),
            winning_cards: best_value.best_cards.clone(),
            is_return: false,
            rake_amount,
            distributable_amount,
        });
    }

    Ok(SettlementResult {
        board: board.to_vec(),
        awards,
        payouts: total_payouts,
        winners: {
            let mut entries = winners.into_values().collect::<Vec<_>>();
            entries.sort_by_key(|winner| winner.seat_no);
            entries
        },
        total_rake,
    })
}

fn split_amount_by_seat_order(
    amount: i64,
    winner_ids: &[String],
    players: &HashMap<String, PlayerShowdown>,
    button_seat: Option<usize>,
) -> HashMap<String, i64> {
    let base = amount / winner_ids.len() as i64;
    let remainder = amount % winner_ids.len() as i64;
    let mut payouts: HashMap<String, i64> = winner_ids
        .iter()
        .cloned()
        .map(|player_id| (player_id, base))
        .collect();

    if remainder == 0 {
        return payouts;
    }

    let ordered_winners = order_winners_after_button(winner_ids, players, button_seat);
    for player_id in ordered_winners.into_iter().take(remainder as usize) {
        *payouts.entry(player_id).or_insert(0) += 1;
    }
    payouts
}

fn order_winners_after_button(
    winner_ids: &[String],
    players: &HashMap<String, PlayerShowdown>,
    button_seat: Option<usize>,
) -> Vec<String> {
    let mut winner_seats: Vec<(usize, String)> = winner_ids
        .iter()
        .map(|player_id| {
            (
                players.get(player_id).expect("winner exists").seat_no,
                player_id.clone(),
            )
        })
        .collect();
    winner_seats.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    if let Some(button_seat) = button_seat {
        let mut after_button: Vec<(usize, String)> = winner_seats
            .iter()
            .filter(|(seat_no, _)| *seat_no > button_seat)
            .cloned()
            .collect();
        let mut before_or_button: Vec<(usize, String)> = winner_seats
            .into_iter()
            .filter(|(seat_no, _)| *seat_no <= button_seat)
            .collect();
        after_button.append(&mut before_or_button);
        after_button
            .into_iter()
            .map(|(_, player_id)| player_id)
            .collect()
    } else {
        winner_seats
            .into_iter()
            .map(|(_, player_id)| player_id)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::poker::{cards::Card, pot::SidePot};

    fn c(text: &str) -> Card {
        Card::new(&text[0..1], &text[1..2]).unwrap()
    }

    fn cards(text: &str) -> Vec<Card> {
        text.split_whitespace().map(c).collect()
    }

    fn player(player_id: &str, seat_no: usize, hole_cards: &str) -> PlayerShowdown {
        PlayerShowdown {
            player_id: player_id.to_string(),
            display_name: player_id.to_string(),
            seat_no,
            hole_cards: cards(hole_cards),
        }
    }

    #[test]
    fn single_winner_takes_main_pot() {
        let result = settle_showdown(
            &cards("AS KS QS 2D 3C"),
            &[player("p1", 1, "JS TS"), player("p2", 2, "AD AC")],
            &[SidePot::new(200, vec!["p1".to_string(), "p2".to_string()])],
            Some(1),
        )
        .unwrap();

        assert_eq!(result.payouts.get("p1"), Some(&200));
        assert_eq!(result.awards[0].winner_ids, vec!["p1"]);
        assert_eq!(result.awards[0].hand_name.as_deref(), Some("royal_flush"));
    }

    #[test]
    fn tied_players_split_pot() {
        let result = settle_showdown(
            &cards("AS KS QS JS TS"),
            &[player("p1", 1, "2D 3C"), player("p2", 2, "4D 5C")],
            &[SidePot::new(200, vec!["p1".to_string(), "p2".to_string()])],
            Some(1),
        )
        .unwrap();

        assert_eq!(result.payouts.get("p1"), Some(&100));
        assert_eq!(result.payouts.get("p2"), Some(&100));
    }

    #[test]
    fn tied_full_house_with_different_deuces_splits_pot() {
        let result = settle_showdown(
            &cards("KD KS AD 2C KH"),
            &[player("p1", 1, "9D 2S"), player("p2", 2, "JH 2D")],
            &[SidePot::new(400, vec!["p1".to_string(), "p2".to_string()])],
            Some(1),
        )
        .unwrap();

        assert_eq!(result.awards[0].hand_name.as_deref(), Some("full_house"));
        assert_eq!(result.awards[0].winner_ids, vec!["p1", "p2"]);
        assert_eq!(result.payouts.get("p1"), Some(&200));
        assert_eq!(result.payouts.get("p2"), Some(&200));
        assert_eq!(result.winners.len(), 2);
    }

    #[test]
    fn settlement_snapshot_serializes_cards_as_strings() {
        let result = settle_showdown(
            &cards("AS KS QS 2D 3C"),
            &[player("p1", 1, "JS TS")],
            &[SidePot::new(200, vec!["p1".to_string()])],
            Some(1),
        )
        .unwrap();

        let snapshot = settlement_snapshot_value(&result);
        assert!(snapshot["board"][0].is_string());
        assert!(snapshot["winners"][0]["hole_cards"][0].is_string());
        assert!(snapshot["winners"][0]["best_cards"][0].is_string());
    }

    #[test]
    fn calculates_five_percent_rake_per_pot() {
        assert_eq!(
            calculate_rake(
                1_001,
                RakeConfig {
                    enabled: true,
                    rate_bps: 500,
                    min_amount: 5,
                    max_amount: 400
                }
            ),
            RakeBreakdown {
                pot_amount: 1_001,
                rake_amount: 50,
                distributable_amount: 951
            }
        );
    }

    #[test]
    fn disabled_rake_keeps_the_whole_pot() {
        assert_eq!(
            calculate_rake(
                500,
                RakeConfig {
                    enabled: false,
                    rate_bps: 500,
                    min_amount: 5,
                    max_amount: 400
                }
            ),
            RakeBreakdown {
                pot_amount: 500,
                rake_amount: 0,
                distributable_amount: 500
            }
        );
    }

    #[test]
    fn global_rake_is_allocated_proportionally_with_integer_remainders() {
        let config = RakeConfig {
            enabled: true,
            rate_bps: 500,
            min_amount: 0,
            max_amount: 400,
        };
        let pots = vec![
            SidePot::new(150, vec!["a".into(), "b".into(), "c".into()]),
            SidePot::new(500, vec!["b".into(), "c".into()]),
            SidePot { amount: 200, eligible_player_ids: vec![], is_return: true, return_to_player_id: Some("c".into()) },
        ];
        assert_eq!(allocate_rake_by_pot(&pots, config), vec![7, 25, 0]);
        assert_eq!(allocate_rake_by_pot(&pots, RakeConfig { rate_bps: 77, ..config }), vec![1, 4, 0]);
        assert_eq!(allocate_rake_by_pot(&pots, RakeConfig { min_amount: 50, max_amount: 50, ..config }), vec![12, 38, 0]);
    }

    #[test]
    fn showdown_splits_one_global_rake_and_preserves_chips() {
        let pots = vec![
            SidePot::new(200, vec!["a".into(), "b".into(), "c".into(), "d".into()]),
            SidePot::new(300, vec!["b".into(), "c".into(), "d".into()]),
            SidePot::new(300, vec!["c".into(), "d".into()]),
            SidePot { amount: 200, eligible_player_ids: vec![], is_return: true, return_to_player_id: Some("d".into()) },
        ];
        let result = settle_showdown_with_rake(
            &cards("AS KS QS JS TS"),
            &[player("a", 1, "2D 3C"), player("b", 2, "4D 5C"), player("c", 3, "6D 7C"), player("d", 4, "8D 9C")],
            &pots,
            Some(1),
            RakeConfig { enabled: true, rate_bps: 500, min_amount: 0, max_amount: 400 },
        ).unwrap();
        assert_eq!(result.awards.iter().map(|award| award.rake_amount).collect::<Vec<_>>(), vec![10, 15, 15, 0]);
        assert_eq!(result.total_rake, 40);
        assert_eq!(result.payouts.values().sum::<i64>() + result.total_rake, 1_000);
        assert!(validate_settlement_amounts(&result).is_ok());
    }

    #[test]
    fn tied_players_split_single_pot_after_rake() {
        let result = settle_showdown_with_rake(
            &cards("AS KS QS JS TS"),
            &[player("a", 1, "2D 3C"), player("b", 2, "4D 5C")],
            &[SidePot::new(200, vec!["a".into(), "b".into()])],
            Some(1),
            RakeConfig { enabled: true, rate_bps: 500, min_amount: 0, max_amount: 400 },
        ).unwrap();
        assert_eq!(result.payouts["a"], 95);
        assert_eq!(result.payouts["b"], 95);
        assert!(validate_settlement_amounts(&result).is_ok());
    }

    #[test]
    fn applies_minimum_and_maximum_rake_amounts() {
        let config = RakeConfig {
            enabled: true,
            rate_bps: 500,
            min_amount: 5,
            max_amount: 400,
        };
        assert_eq!(calculate_rake(10, config).rake_amount, 5);
        assert_eq!(calculate_rake(1_000, config).rake_amount, 50);
        assert_eq!(calculate_rake(100_000, config).rake_amount, 400);
        assert_eq!(calculate_rake(3, config).rake_amount, 3);
    }

    #[test]
    fn validates_pot_payout_and_rake_conservation() {
        let result = settle_showdown_with_rake(
            &cards("AS KS QS 2D 3C"),
            &[player("p1", 1, "JS TS"), player("p2", 2, "AD AC")],
            &[SidePot::new(201, vec!["p1".to_string(), "p2".to_string()])],
            Some(1),
            RakeConfig {
                enabled: true,
                rate_bps: 500,
                min_amount: 5,
                max_amount: 400,
            },
        )
        .unwrap();
        assert!(validate_settlement_amounts(&result).is_ok());
    }

    #[test]
    fn rejects_tampered_settlement_amounts() {
        let mut result = settle_showdown(
            &cards("AS KS QS 2D 3C"),
            &[player("p1", 1, "JS TS"), player("p2", 2, "AD AC")],
            &[SidePot::new(200, vec!["p1".to_string(), "p2".to_string()])],
            Some(1),
        )
        .unwrap();
        *result.payouts.get_mut("p1").unwrap() += 1;
        assert!(validate_settlement_amounts(&result).is_err());
    }
}
