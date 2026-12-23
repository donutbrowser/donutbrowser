//! The version of an object a write was made against. Two devices that change
//! the same object at the same time would else overwrite each other unseen.

use serde_json::Value;

use crate::error::ApiError;
use crate::index::same_etag;
use crate::jsval::Field;
use crate::store::HeadOutput;

#[derive(Debug, PartialEq)]
pub enum Expected {
  /// There is no such object yet.
  Nothing,
  Version(String),
}

impl Expected {
  /// An ETag, or `null` for no object. A field that is left out asks for no
  /// check.
  pub fn parse(field: Field) -> Result<Option<Self>, ApiError> {
    match field {
      Field::Undefined => Ok(None),
      Field::Value(Value::Null) => Ok(Some(Self::Nothing)),
      Field::Value(Value::String(etag)) => Ok(Some(Self::Version(etag.clone()))),
      Field::Value(_) => Err(ApiError::bad_request("expected must be an ETag or null")),
    }
  }

  pub fn is(&self, current: Option<&HeadOutput>) -> bool {
    match (self, current) {
      (Self::Nothing, None) => true,
      (Self::Version(etag), Some(head)) => same_etag(head.etag.as_deref(), Some(etag)),
      _ => false,
    }
  }
}
