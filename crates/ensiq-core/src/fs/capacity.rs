//! ASR SCSI image size policy (2 GiB recommended, 8 GiB ceiling).

pub const DEFAULT_FORMAT_SIZE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const WARN_ABOVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const REFUSE_ABOVE_BYTES: u64 = 8 * 1024 * 1024 * 1024;

/// User acknowledged images larger than the safe ASR self-format range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Force(pub bool);

impl Force {
    pub const NO: Force = Force(false);
    pub const YES: Force = Force(true);
}

/// Capacity tier for a requested image size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapacityClass {
    /// At or below 2 GiB — recommended default.
    Recommended,
    /// Above 2 GiB but not above 8 GiB — warn in UI.
    WarnLarge,
    /// Above 8 GiB — refuse unless [`Force::YES`].
    RefuseOrConfirm,
}

/// Classify `size_bytes` without applying the force gate.
pub fn classify_capacity(size_bytes: u64) -> CapacityClass {
    if size_bytes > REFUSE_ABOVE_BYTES {
        CapacityClass::RefuseOrConfirm
    } else if size_bytes > WARN_ABOVE_BYTES {
        CapacityClass::WarnLarge
    } else {
        CapacityClass::Recommended
    }
}

/// Apply capacity policy; returns the class on success.
pub fn check_capacity(size_bytes: u64, force: Force) -> Result<CapacityClass, CapacityPolicyError> {
    let class = classify_capacity(size_bytes);
    if class == CapacityClass::RefuseOrConfirm && !force.0 {
        return Err(CapacityPolicyError::Refused);
    }
    Ok(class)
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CapacityPolicyError {
    #[error("image size exceeds 8 GiB Ensoniq FAT ceiling without force confirmation")]
    Refused,
}