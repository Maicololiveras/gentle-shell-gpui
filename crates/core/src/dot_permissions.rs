//! Gentle Dot's additional consent gate, independent of session permissions.

use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Policy {
    Allow,
    #[default]
    Ask,
    Deny,
}

impl Policy {
    pub fn from_json(value: &Value) -> Self {
        match value.as_str() {
            Some("allow") => Self::Allow,
            Some("deny") => Self::Deny,
            _ => Self::Ask,
        }
    }

    pub fn to_json(self) -> Value {
        let value = match self {
            Self::Allow => "allow",
            Self::Ask => "ask",
            Self::Deny => "deny",
        };
        Value::String(value.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn missing_or_invalid_policy_always_asks() {
        assert_eq!(Policy::default(), Policy::Ask);
        for value in [json!(null), json!(true), json!(["allow"]), json!("Allow")] {
            assert_eq!(Policy::from_json(&value), Policy::Ask);
        }
    }

    #[test]
    fn explicit_choices_survive_reload() {
        for choice in [Policy::Ask, Policy::Allow, Policy::Deny] {
            assert_eq!(Policy::from_json(&choice.to_json()), choice);
        }
    }
}
