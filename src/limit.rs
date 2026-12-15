use std::{error::Error, fmt};

#[derive(Debug)]
pub(crate) struct Exceeded {
    resource: &'static str,
    maximum: u64,
    unit: &'static str,
}

impl fmt::Display for Exceeded {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "{} exceeds the limit of {} {}",
            self.resource, self.maximum, self.unit
        )
    }
}

impl Error for Exceeded {}

pub(crate) fn bytes(resource: &'static str, size: usize, maximum: u64) -> Result<(), Exceeded> {
    bound(resource, size, maximum, "bytes")
}

pub(crate) fn bound(
    resource: &'static str,
    count: usize,
    maximum: u64,
    unit: &'static str,
) -> Result<(), Exceeded> {
    if count as u64 > maximum {
        return Err(Exceeded {
            resource,
            maximum,
            unit,
        });
    }
    Ok(())
}
