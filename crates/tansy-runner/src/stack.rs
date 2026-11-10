//! Checks the process stack budget before creating any native resources.

/// The process stack budget is below the renderer's documented requirement.
#[derive(Debug, thiserror::Error)]
pub enum StackError {
    /// The soft limit cannot support the renderer's maximum tree depth.
    #[error(
        "main-thread stack limit is {available} bytes; need {required}; run ulimit -s 8192 before launching"
    )]
    Insufficient {
        /// Current soft stack limit in bytes.
        available: u64,
        /// Minimum supported stack budget in bytes.
        required: u64,
    },
}

pub(crate) fn check() -> Result<(), StackError> {
    #[cfg(unix)]
    {
        validate(limit())?;
    }
    Ok(())
}

#[cfg(unix)]
fn limit() -> u64 {
    // rustix reports RLIM_INFINITY as `None`; an unlimited stack satisfies any budget.
    rustix::process::getrlimit(rustix::process::Resource::Stack)
        .current
        .unwrap_or(u64::MAX)
}

#[cfg(any(unix, test))]
fn validate(available: u64) -> Result<(), StackError> {
    let required = tansy_gpui::REQUIRED_STACK_BYTES as u64;
    if available < required {
        return Err(StackError::Insufficient {
            available,
            required,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimum_and_unlimited_pass_but_smaller_limit_fails() {
        let required = tansy_gpui::REQUIRED_STACK_BYTES as u64;
        assert!(validate(required).is_ok());
        assert!(validate(8_372_224).is_ok());
        assert!(validate(8_388_608).is_ok());
        assert!(validate(u64::MAX).is_ok());
        assert!(matches!(
            validate(required - 1),
            Err(StackError::Insufficient { .. })
        ));
    }
}
