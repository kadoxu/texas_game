//! Documentation comment.
//!
//! Documentation comment.

use serde::{Deserialize, Serialize};
use std::fmt::{Display, Formatter};

/// Documentation comment.
pub const SUITS: [&str; 4] = ["S", "H", "D", "C"];

/// Documentation comment.
pub const RANKS: [&str; 13] = [
    "2", "3", "4", "5", "6", "7", "8", "9", "T", "J", "Q", "K", "A",
];

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Card {
    /// Documentation comment.
    pub rank: String,
    /// Documentation comment.
    pub suit: String,
}

impl Card {
    /// Documentation comment.
    pub fn new(rank: impl Into<String>, suit: impl Into<String>) -> Result<Self, String> {
        let rank = rank.into();
        let suit = suit.into();
        if !RANKS.contains(&rank.as_str()) {
            return Err(format!("invalid rank: {rank}"));
        }
        if !SUITS.contains(&suit.as_str()) {
            return Err(format!("invalid suit: {suit}"));
        }
        Ok(Self { rank, suit })
    }
}

impl Display for Card {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{}", self.rank, self.suit)
    }
}

/// Documentation comment.
pub fn build_deck() -> Vec<Card> {
    let mut deck = Vec::with_capacity(52);
    for suit in SUITS {
        for rank in RANKS {
            deck.push(Card {
                rank: rank.to_string(),
                suit: suit.to_string(),
            });
        }
    }
    deck
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_deck_has_52_cards() {
        assert_eq!(build_deck().len(), 52);
    }

    #[test]
    fn card_validation_works() {
        assert!(Card::new("A", "S").is_ok());
        assert!(Card::new("1", "S").is_err());
        assert!(Card::new("A", "X").is_err());
    }
}
