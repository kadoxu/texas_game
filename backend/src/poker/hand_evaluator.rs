//! Documentation comment.

use crate::poker::cards::Card;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

/// Documentation comment.
pub fn rank_value(rank: &str) -> i32 {
    match rank {
        "2" => 2,
        "3" => 3,
        "4" => 4,
        "5" => 5,
        "6" => 6,
        "7" => 7,
        "8" => 8,
        "9" => 9,
        "T" => 10,
        "J" => 11,
        "Q" => 12,
        "K" => 13,
        "A" => 14,
        _ => panic!("invalid rank: {rank}"),
    }
}

#[derive(Clone, Debug, Eq)]
pub struct HandValue {
    /// Documentation comment.
    pub category: i32,
    /// Documentation comment.
    pub tiebreakers: Vec<i32>,
    /// Documentation comment.
    pub name: String,
    /// Documentation comment.
    pub best_cards: Vec<Card>,
}

impl HandValue {
    fn sort_key(&self) -> (i32, Vec<i32>) {
        (self.category, self.tiebreakers.clone())
    }
}

impl PartialEq for HandValue {
    fn eq(&self, other: &Self) -> bool {
        self.category == other.category && self.tiebreakers == other.tiebreakers
    }
}

impl Ord for HandValue {
    fn cmp(&self, other: &Self) -> Ordering {
        self.sort_key().cmp(&other.sort_key())
    }
}

impl PartialOrd for HandValue {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Documentation comment.
pub fn evaluate_hand(cards: &[Card]) -> Result<HandValue, String> {
    if !(5..=7).contains(&cards.len()) {
        return Err("hand evaluation requires 5 to 7 cards".to_string());
    }
    let unique: HashSet<String> = cards.iter().map(ToString::to_string).collect();
    if unique.len() != cards.len() {
        return Err("duplicate cards are not allowed".to_string());
    }

    let mut best: Option<HandValue> = None;
    for combo in combinations(cards, 5) {
        let value = evaluate_five_cards(&combo);
        if best.as_ref().is_none_or(|current| value > *current) {
            best = Some(value);
        }
    }
    Ok(best.expect("at least one combination exists"))
}

/// Documentation comment.
pub fn compare_hands(left: &[Card], right: &[Card]) -> Result<i32, String> {
    let left_value = evaluate_hand(left)?;
    let right_value = evaluate_hand(right)?;
    Ok(match left_value.cmp(&right_value) {
        Ordering::Greater => 1,
        Ordering::Less => -1,
        Ordering::Equal => 0,
    })
}

fn evaluate_five_cards(cards: &[Card]) -> HandValue {
    let mut values: Vec<i32> = cards.iter().map(|card| rank_value(&card.rank)).collect();
    values.sort_unstable_by(|a, b| b.cmp(a));
    let counts = count_values(&values);
    let mut count_groups: Vec<(i32, i32)> = counts
        .iter()
        .map(|(&value, &count)| (value, count))
        .collect();
    count_groups.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
    let is_flush = cards.iter().all(|card| card.suit == cards[0].suit);
    let straight_high = find_straight_high(&values);

    if is_flush {
        if let Some(high) = straight_high {
            return HandValue {
                category: 8,
                tiebreakers: vec![high],
                name: if high == 14 {
                    "royal_flush".to_string()
                } else {
                    "straight_flush".to_string()
                },
                best_cards: cards.to_vec(),
            };
        }
    }

    if count_groups[0].1 == 4 {
        let four_value = count_groups[0].0;
        let kicker = values
            .iter()
            .copied()
            .find(|value| *value != four_value)
            .unwrap();
        return HandValue {
            category: 7,
            tiebreakers: vec![four_value, kicker],
            name: "four_of_a_kind".to_string(),
            best_cards: cards.to_vec(),
        };
    }

    if count_groups[0].1 == 3 && count_groups[1].1 == 2 {
        return HandValue {
            category: 6,
            tiebreakers: vec![count_groups[0].0, count_groups[1].0],
            name: "full_house".to_string(),
            best_cards: cards.to_vec(),
        };
    }

    if is_flush {
        return HandValue {
            category: 5,
            tiebreakers: values.clone(),
            name: "flush".to_string(),
            best_cards: cards.to_vec(),
        };
    }

    if let Some(high) = straight_high {
        return HandValue {
            category: 4,
            tiebreakers: vec![high],
            name: "straight".to_string(),
            best_cards: cards.to_vec(),
        };
    }

    if count_groups[0].1 == 3 {
        let trip_value = count_groups[0].0;
        let kickers: Vec<i32> = values
            .iter()
            .copied()
            .filter(|value| *value != trip_value)
            .collect();
        return HandValue {
            category: 3,
            tiebreakers: {
                let mut v = vec![trip_value];
                v.extend(kickers);
                v
            },
            name: "three_of_a_kind".to_string(),
            best_cards: cards.to_vec(),
        };
    }

    let mut pair_values: Vec<i32> = counts
        .iter()
        .filter_map(|(&value, &count)| (count == 2).then_some(value))
        .collect();
    pair_values.sort_unstable_by(|a, b| b.cmp(a));
    if pair_values.len() == 2 {
        let kicker = values
            .iter()
            .copied()
            .find(|value| !pair_values.contains(value))
            .unwrap();
        return HandValue {
            category: 2,
            tiebreakers: vec![pair_values[0], pair_values[1], kicker],
            name: "two_pair".to_string(),
            best_cards: cards.to_vec(),
        };
    }

    if pair_values.len() == 1 {
        let pair_value = pair_values[0];
        let kickers: Vec<i32> = values
            .iter()
            .copied()
            .filter(|value| *value != pair_value)
            .collect();
        let mut tiebreakers = vec![pair_value];
        tiebreakers.extend(kickers);
        return HandValue {
            category: 1,
            tiebreakers,
            name: "pair".to_string(),
            best_cards: cards.to_vec(),
        };
    }

    HandValue {
        category: 0,
        tiebreakers: values,
        name: "high_card".to_string(),
        best_cards: cards.to_vec(),
    }
}

fn find_straight_high(values: &[i32]) -> Option<i32> {
    let mut unique: HashSet<i32> = values.iter().copied().collect();
    if unique.contains(&14) {
        unique.insert(1);
    }
    for high in (5..=14).rev() {
        if (high - 4..=high).all(|value| unique.contains(&value)) {
            return Some(high);
        }
    }
    None
}

fn count_values(values: &[i32]) -> HashMap<i32, i32> {
    let mut map = HashMap::new();
    for value in values {
        *map.entry(*value).or_insert(0) += 1;
    }
    map
}

fn combinations(cards: &[Card], choose: usize) -> Vec<Vec<Card>> {
    let mut result = Vec::new();
    let mut current = Vec::with_capacity(choose);

    fn dfs(
        cards: &[Card],
        choose: usize,
        start: usize,
        current: &mut Vec<Card>,
        result: &mut Vec<Vec<Card>>,
    ) {
        if current.len() == choose {
            result.push(current.clone());
            return;
        }
        for index in start..cards.len() {
            current.push(cards[index].clone());
            dfs(cards, choose, index + 1, current, result);
            current.pop();
        }
    }

    dfs(cards, choose, 0, &mut current, &mut result);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(text: &str) -> Card {
        Card::new(&text[0..1], &text[1..2]).unwrap()
    }

    fn cards(text: &str) -> Vec<Card> {
        text.split_whitespace().map(c).collect()
    }

    fn assert_stronger(left: &str, right: &str) {
        assert_eq!(compare_hands(&cards(left), &cards(right)).unwrap(), 1);
    }

    fn assert_tie(left: &str, right: &str) {
        assert_eq!(compare_hands(&cards(left), &cards(right)).unwrap(), 0);
    }

    #[test]
    fn evaluates_basic_hand_categories() {
        let cases = [
            ("AS KD 9H 5C 2D", "high_card"),
            ("AS AD 9H 5C 2D", "pair"),
            ("AS AD 9H 9C 2D", "two_pair"),
            ("AS AD AH 5C 2D", "three_of_a_kind"),
            ("AS KS QS JS TD", "straight"),
            ("AS 9S 7S 5S 2S", "flush"),
            ("AS AD AH 5C 5D", "full_house"),
            ("AS AD AH AC 2D", "four_of_a_kind"),
            ("9S 8S 7S 6S 5S", "straight_flush"),
            ("AS KS QS JS TS", "royal_flush"),
        ];

        for (text, expected) in cases {
            assert_eq!(evaluate_hand(&cards(text)).unwrap().name, expected);
        }
    }

    #[test]
    fn wheel_straight_is_5_high() {
        let value = evaluate_hand(&cards("AS 2D 3H 4C 5S")).unwrap();
        assert_eq!(value.name, "straight");
        assert_eq!(value.tiebreakers, vec![5]);
    }

    #[test]
    fn nlhe_hand_categories_are_ordered_from_royal_flush_to_high_card() {
        let ordered = [
            "AS KS QS JS TS",
            "9S 8S 7S 6S 5S",
            "AS AD AH AC 2D",
            "KS KD KH 2C 2D",
            "AS 9S 6S 4S 2S",
            "TS 9D 8H 7C 6S",
            "7S 7D 7H KC 4D",
            "KS KD 5H 5C 9D",
            "QS QD 8H 4C 2D",
            "AS KD 9H 5C 2D",
        ];

        for pair in ordered.windows(2) {
            assert_stronger(pair[0], pair[1]);
        }
    }

    #[test]
    fn nlhe_straight_rules_handle_wheel_and_reject_wraparound() {
        assert_stronger("2S 3D 4H 5C 6S", "AS 2D 3H 4C 5S");
        assert_stronger("AS KD QH JC TS", "KS QD JH TC 9S");

        let wraparound = evaluate_hand(&cards("QS KD AH 2C 3S")).unwrap();
        assert_eq!(wraparound.name, "high_card");
        assert_eq!(wraparound.tiebreakers, vec![14, 13, 12, 3, 2]);
    }

    #[test]
    fn nlhe_tiebreakers_follow_standard_rules() {
        assert_stronger("AS AD AH AC KD", "AS AD AH AC QD");
        assert_stronger("8S 8D 8H 5C 5D", "7S 7D 7H AC AD");
        assert_stronger("8S 8D 8H 5C 5D", "8C 8H 8D 4S 4D");
        assert_stronger("AS 9S 6S 4S 3S", "AS 9S 6S 4S 2S");
        assert_stronger("7S 7D 7H AC KD", "7C 7D 7H AD QD");
        assert_stronger("KS KD 8H 8C 2D", "KS KD 7H 7C AD");
        assert_stronger("KS KD 8H 8C AD", "KS KD 8H 8C QD");
        assert_stronger("QS QD AH KC 9D", "QS QD AH JC 9D");
        assert_stronger("AS KD QH 9C 3D", "AS KD QH 8C 7D");
    }

    #[test]
    fn suits_do_not_break_ties() {
        assert_tie("AS KD QH 9C 3D", "AH KC QD 9S 3C");
        assert_tie("AS 9S 6S 4S 2S", "AH 9H 6H 4H 2H");
    }

    #[test]
    fn duplicate_cards_are_rejected() {
        assert!(evaluate_hand(&cards("AS AS QS JS TS")).is_err());
    }

    #[test]
    fn pair_uses_kickers_to_break_tie() {
        let stronger = cards("AS AD KH 9C 2D");
        let weaker = cards("AH AC QH 9D 2C");
        assert_eq!(compare_hands(&stronger, &weaker).unwrap(), 1);
    }

    #[test]
    fn same_full_house_with_different_suits_ties() {
        let left = cards("KD KS AD 2C KH 9D 2S");
        let right = cards("KD KS AD 2C KH JH 2D");
        let left_value = evaluate_hand(&left).unwrap();
        let right_value = evaluate_hand(&right).unwrap();

        assert_eq!(left_value.name, "full_house");
        assert_eq!(right_value.name, "full_house");
        assert_eq!(left_value.tiebreakers, vec![13, 2]);
        assert_eq!(right_value.tiebreakers, vec![13, 2]);
        assert_eq!(compare_hands(&left, &right).unwrap(), 0);
    }
}
