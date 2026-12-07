//! Documentation comment.

/// Documentation comment.
pub const STREET_SEQUENCE: [&str; 5] = ["preflop", "flop", "turn", "river", "showdown"];

#[derive(Clone, Debug, Default)]
pub struct HandStateMachine {
    /// Documentation comment.
    pub street: String,
}

impl HandStateMachine {
    /// Documentation comment.
    pub fn new() -> Self {
        Self {
            street: "preflop".to_string(),
        }
    }

    /// Documentation comment.
    pub fn can_advance(&self) -> bool {
        self.street != "showdown"
    }

    /// Documentation comment.
    pub fn advance(&mut self) -> String {
        let index = STREET_SEQUENCE
            .iter()
            .position(|item| *item == self.street)
            .unwrap_or(0);
        if index + 1 >= STREET_SEQUENCE.len() {
            return self.street.clone();
        }
        self.street = STREET_SEQUENCE[index + 1].to_string();
        self.street.clone()
    }

    /// Documentation comment.
    pub fn reset_for_new_hand(&mut self) {
        self.street = "preflop".to_string();
    }
}

#[cfg(test)]
mod tests {
    use super::HandStateMachine;

    #[test]
    fn advances_in_order() {
        let mut machine = HandStateMachine::new();
        assert_eq!(machine.advance(), "flop");
        assert_eq!(machine.advance(), "turn");
        assert_eq!(machine.advance(), "river");
        assert_eq!(machine.advance(), "showdown");
        assert_eq!(machine.advance(), "showdown");
    }
}
