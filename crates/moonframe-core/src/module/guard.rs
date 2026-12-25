//! Who may message a mod or a component: its `guarded` field.
use {crate::Error, mlua::Value};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Guard {
    /// Any mod may.
    #[default]
    Open,
    /// No other mod may, or for a component, nothing but what draws it and
    /// what it draws.
    Guarded,
    /// Nor may what draws it, which has only its props: for a component that
    /// does on a click what the mod around it is not trusted to do.
    Alone,
}

impl Guard {
    pub(super) fn of_mod(guarded: bool) -> Self {
        if guarded {
            Self::Guarded
        } else {
            Self::Open
        }
    }

    pub(super) fn of_component(value: &Value) -> Result<Self, Error> {
        match value {
            Value::Nil => Ok(Self::Open),
            Value::Boolean(guarded) => Ok(Self::of_mod(*guarded)),
            Value::String(text) if text.as_bytes() == b"alone" => Ok(Self::Alone),
            _ => Err(Error::new("guarded must be true, false or \"alone\"")),
        }
    }
}
