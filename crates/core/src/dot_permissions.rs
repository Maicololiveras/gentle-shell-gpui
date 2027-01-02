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

/// Optional capabilities scoped to the verified assistant, never a project tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Features {
    pub memory: bool,
    pub delegate: bool,
}

impl Features {
    pub fn read(value: &Value, dedicated: bool) -> Self {
        if !dedicated {
            return Self::default();
        }
        <Self as serde::Deserialize>::deserialize(value).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn private_dot_features_require_separate_explicit_choices_and_a_dedicated_session() {
        for value in [
            json!(null),
            json!({}),
            json!({"memory":"true"}),
            json!({"delegate":1}),
        ] {
            assert_eq!(Features::read(&value, true), Features::default());
        }
        let memory = Features::read(&json!({"memory":true}), true);
        assert!(memory.memory && !memory.delegate);
        let delegate = Features::read(&json!({"delegate":true}), true);
        assert!(delegate.delegate && !delegate.memory);
        let both = json!({"memory":true,"delegate":true});
        assert_eq!(Features::read(&both, false), Features::default());
        assert_eq!(
            Features::read(&both, true),
            Features {
                memory: true,
                delegate: true
            }
        );
    }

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
