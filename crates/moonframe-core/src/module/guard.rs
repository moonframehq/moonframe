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
    /// Only the mods of its own package (or app folder) may: for the parts of
    /// one that does on a click what other packages are not trusted to do.
    Package,
    /// Nor may what draws it, which has only its props: for a component that
    /// does on a click what the mod around it is not trusted to do.
    Alone,
}

impl Guard {
    pub(super) fn of_mod(value: &Value) -> Result<Self, Error> {
        match value {
            Value::Nil => Ok(Self::Open),
            Value::Boolean(guarded) => Ok(Self::of_flag(*guarded)),
            Value::String(text) if text.as_bytes() == b"package" => Ok(Self::Package),
            _ => Err(Error::new("guarded must be true, false or \"package\"")),
        }
    }

    fn of_flag(guarded: bool) -> Self {
        if guarded {
            Self::Guarded
        } else {
            Self::Open
        }
    }

    pub(super) fn of_component(value: &Value) -> Result<Self, Error> {
        match value {
            Value::Nil => Ok(Self::Open),
            Value::Boolean(guarded) => Ok(Self::of_flag(*guarded)),
            Value::String(text) if text.as_bytes() == b"alone" => Ok(Self::Alone),
            _ => Err(Error::new("guarded must be true, false or \"alone\"")),
        }
    }
}
