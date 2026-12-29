use super::*;
use crate::binary::{DecodeError, DecodeProfile};
use crate::document::{VectorLimits, decode_with_vector_limits};
use crate::values::STATE_BYTES;

#[derive(Debug, PartialEq, Eq)]
pub enum OpenError {
    Decode(DecodeError),
    Runtime(Error),
}

#[derive(Clone, Default)]
pub(super) struct StateUsage {
    sizes: Vec<usize>,
    remaining: usize,
}

impl StateUsage {
    pub(super) fn admit(values: Values<'_>, slots: &[Value]) -> Result<Self> {
        let mut usage = Self {
            sizes: Vec::with_capacity(slots.len()),
            remaining: STATE_BYTES,
        };
        for &slot in slots {
            let before = usage.remaining;
            values.charge_state(slot, &mut usage.remaining, 0)?;
            usage.sizes.push(before - usage.remaining);
        }
        Ok(usage)
    }

    pub(super) fn replace(&mut self, values: Values<'_>, id: SlotId, value: Value) -> Result<()> {
        let size = self
            .sizes
            .get_mut(id.0 as usize)
            .ok_or(Error::InvalidReference)?;
        let available = self
            .remaining
            .checked_add(*size)
            .ok_or(Error::Limit("state memory limit"))?;
        let mut left = available;
        values.charge_state(value, &mut left, 0)?;
        *size = available - left;
        self.remaining = left;
        Ok(())
    }
}

impl<'a> Session<'a> {
    pub fn open_restricted(
        bytes: &'a [u8],
        trust: Trust,
        initial: &[(SlotId, Input<'_>)],
        bindings: &[crate::host::NamedBinding<'_, 'a>],
    ) -> std::result::Result<Self, OpenError> {
        Self::open_restricted_with_environment(
            bytes,
            trust,
            initial,
            bindings,
            Environment::default(),
        )
    }

    pub fn open_restricted_with_environment(
        bytes: &'a [u8],
        trust: Trust,
        initial: &[(SlotId, Input<'_>)],
        bindings: &[crate::host::NamedBinding<'_, 'a>],
        environment: Environment<'a>,
    ) -> std::result::Result<Self, OpenError> {
        if trust == Trust::App {
            return Err(OpenError::Runtime(Error::AccessDenied));
        }
        let doc =
            decode_with_vector_limits(bytes, DecodeProfile::Standard, VectorLimits::UNTRUSTED)
                .map_err(OpenError::Decode)?;
        Self::start_restricted(doc, trust, initial, bindings, environment).map(|session| *session)
    }

    pub(crate) fn start_restricted(
        doc: impl Into<std::sync::Arc<Document<'a>>>,
        trust: Trust,
        initial: &[(SlotId, Input<'_>)],
        bindings: &[crate::host::NamedBinding<'_, 'a>],
        environment: Environment<'a>,
    ) -> std::result::Result<Box<Self>, OpenError> {
        Self::start_restricted_with_chunks(doc, trust, initial, None, bindings, environment)
    }

    pub(crate) fn start_restricted_with_chunks(
        doc: impl Into<std::sync::Arc<Document<'a>>>,
        trust: Trust,
        initial: &[(SlotId, Input<'_>)],
        streamed: Option<StreamedSlots<'_>>,
        bindings: &[crate::host::NamedBinding<'_, 'a>],
        environment: Environment<'a>,
    ) -> std::result::Result<Box<Self>, OpenError> {
        let doc = doc.into();
        if doc.sources.len() > 32 {
            return Err(OpenError::Runtime(Error::Limit("source subscriptions")));
        }
        Self::start(
            doc,
            trust,
            initial,
            streamed,
            bindings,
            true,
            Some(Box::new(environment)),
        )
        .map_err(OpenError::Runtime)
    }
}
