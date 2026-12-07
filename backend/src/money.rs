//! Shared money formatting helpers.

pub fn format_chips(value: i64) -> String {
    let sign = if value < 0 { "-" } else { "" };
    let digits = value.abs().to_string();
    let mut result = String::new();
    for (index, character) in digits.chars().rev().enumerate() {
        if index > 0 && index % 3 == 0 {
            result.push(',');
        }
        result.push(character);
    }
    let formatted = result.chars().rev().collect::<String>();
    format!("{sign}{formatted}")
}

pub fn format_chip_map(
    map: &std::collections::HashMap<String, i64>,
) -> std::collections::HashMap<String, String> {
    map.iter()
        .map(|(key, value)| (key.clone(), format_chips(*value)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::format_chips;

    #[test]
    fn formats_chips_with_group_separators() {
        assert_eq!(format_chips(0), "0");
        assert_eq!(format_chips(999), "999");
        assert_eq!(format_chips(1_000), "1,000");
        assert_eq!(format_chips(1_234_567), "1,234,567");
        assert_eq!(format_chips(-10_000), "-10,000");
    }
}
