//! The `Uuid` and `Date` scalars of the public GraphQL schema.
//!
//! Thoth owns these two types so that their GraphQL names do not depend on
//! the GraphQL library: Juniper names the scalars of `uuid::Uuid` and
//! `chrono::NaiveDate` itself, and has renamed both between releases. Every
//! client document that declares a `Uuid` or `Date` variable depends on the
//! names staying as they are.
//!
//! Each type is a transparent wrapper: it is stored, serialized and parsed
//! exactly as the type it wraps, and dereferences to it. The messages for a
//! value that does not parse are the ones the API has always returned.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::Deref;
use std::str::FromStr;

// A universally unique identifier. No doc comment: the scalar has no
// description in the schema.
#[cfg_attr(
    feature = "backend",
    derive(diesel_derive_newtype::DieselNewType, juniper::GraphQLScalar),
    graphql(name = "Uuid", with = uuid_scalar, parse_token(String))
)]
#[derive(
    Debug, Copy, Clone, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
#[serde(transparent)]
pub struct Uuid(uuid::Uuid);

impl Uuid {
    pub fn new_v4() -> Self {
        Uuid(uuid::Uuid::new_v4())
    }

    pub fn parse_str(input: &str) -> Result<Self, uuid::Error> {
        uuid::Uuid::parse_str(input).map(Uuid)
    }

    pub const fn nil() -> Self {
        Uuid(uuid::Uuid::nil())
    }

    pub const fn max() -> Self {
        Uuid(uuid::Uuid::max())
    }

    pub const fn from_u128(value: u128) -> Self {
        Uuid(uuid::Uuid::from_u128(value))
    }

    pub const fn from_u64_pair(high: u64, low: u64) -> Self {
        Uuid(uuid::Uuid::from_u64_pair(high, low))
    }

    /// The wrapped identifier.
    pub const fn into_inner(self) -> uuid::Uuid {
        self.0
    }
}

impl Deref for Uuid {
    type Target = uuid::Uuid;

    fn deref(&self) -> &uuid::Uuid {
        &self.0
    }
}

impl From<uuid::Uuid> for Uuid {
    fn from(value: uuid::Uuid) -> Self {
        Uuid(value)
    }
}

impl From<Uuid> for uuid::Uuid {
    fn from(value: Uuid) -> Self {
        value.0
    }
}

impl FromStr for Uuid {
    type Err = uuid::Error;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        uuid::Uuid::from_str(input).map(Uuid)
    }
}

impl fmt::Display for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

// A calendar date without a time zone. The description is the one the
// schema has always published for this scalar.
#[cfg_attr(
    feature = "backend",
    derive(diesel_derive_newtype::DieselNewType, juniper::GraphQLScalar),
    graphql(
        name = "Date",
        with = date_scalar,
        parse_token(String),
        specified_by_url = "https://graphql-scalars.dev/docs/scalars/date",
        description = "Date in the proleptic Gregorian calendar (without time zone).\n\nRepresents a description of the date (as used for birthdays, for example).\nIt cannot represent an instant on the time-line.\n\n[`Date` scalar][1] compliant.\n\nSee also [`chrono::NaiveDate`][2] for details.\n\n[1]: https://graphql-scalars.dev/docs/scalars/date\n[2]: https://docs.rs/chrono/latest/chrono/naive/struct.NaiveDate.html"
    )
)]
#[derive(Debug, Copy, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(transparent)]
pub struct Date(NaiveDate);

impl Date {
    /// The wrapped date.
    pub const fn into_inner(self) -> NaiveDate {
        self.0
    }
}

impl Deref for Date {
    type Target = NaiveDate;

    fn deref(&self) -> &NaiveDate {
        &self.0
    }
}

impl From<NaiveDate> for Date {
    fn from(value: NaiveDate) -> Self {
        Date(value)
    }
}

impl From<Date> for NaiveDate {
    fn from(value: Date) -> Self {
        value.0
    }
}

impl FromStr for Date {
    type Err = chrono::ParseError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        NaiveDate::from_str(input).map(Date)
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl PartialEq<NaiveDate> for Date {
    fn eq(&self, other: &NaiveDate) -> bool {
        self.0 == *other
    }
}

impl PartialOrd<NaiveDate> for Date {
    fn partial_cmp(&self, other: &NaiveDate) -> Option<std::cmp::Ordering> {
        self.0.partial_cmp(other)
    }
}

impl std::ops::Sub for Date {
    type Output = chrono::TimeDelta;

    fn sub(self, other: Date) -> chrono::TimeDelta {
        self.0 - other.0
    }
}

impl std::ops::Sub<NaiveDate> for Date {
    type Output = chrono::TimeDelta;

    fn sub(self, other: NaiveDate) -> chrono::TimeDelta {
        self.0 - other
    }
}

#[cfg(feature = "backend")]
mod uuid_scalar {
    use super::Uuid;
    use juniper::{Scalar, ScalarValue};

    pub(super) fn to_output(value: &Uuid) -> String {
        value.0.to_string()
    }

    pub(super) fn from_input(value: &Scalar<impl ScalarValue>) -> Result<Uuid, String> {
        value
            .try_as_str()
            .ok_or_else(|| format!("Expected `String`, found: {}", **value))
            .and_then(|text| {
                Uuid::parse_str(text).map_err(|e| format!("Failed to parse `Uuid`: {e}"))
            })
    }
}

#[cfg(feature = "backend")]
mod date_scalar {
    use super::Date;
    use chrono::NaiveDate;
    use juniper::{Scalar, ScalarValue};

    const FORMAT: &str = "%Y-%m-%d";

    pub(super) fn to_output(value: &Date) -> String {
        value.0.format(FORMAT).to_string()
    }

    pub(super) fn from_input(value: &Scalar<impl ScalarValue>) -> Result<Date, String> {
        value
            .try_as_str()
            .ok_or_else(|| format!("Expected `String`, found: {}", **value))
            .and_then(|text| {
                NaiveDate::parse_from_str(text, FORMAT)
                    .map(Date)
                    .map_err(|e| format!("Invalid `Date`: {e}"))
            })
    }
}

#[cfg(all(test, feature = "backend"))]
mod tests {
    use super::{Date, Uuid};
    use juniper::{DefaultScalarValue, FromInputValue, InputValue, ToScalarValue};

    fn text(value: &str) -> InputValue<DefaultScalarValue> {
        InputValue::scalar(value.to_string())
    }

    #[test]
    fn a_uuid_is_read_and_written_as_its_hyphenated_string() {
        let raw = "123e4567-e89b-12d3-a456-426655440000";
        let parsed = Uuid::from_input_value(&text(raw)).expect("a UUID parses");
        assert_eq!(parsed, Uuid::parse_str(raw).unwrap());
        let written: DefaultScalarValue = parsed.to_scalar_value();
        assert_eq!(written, DefaultScalarValue::String(raw.to_string()));
    }

    #[test]
    fn a_date_is_read_and_written_as_year_month_day() {
        let parsed = Date::from_input_value(&text("2024-02-29")).expect("a date parses");
        assert_eq!(
            parsed.into_inner(),
            chrono::NaiveDate::from_ymd_opt(2024, 2, 29).unwrap()
        );
        let written: DefaultScalarValue = parsed.to_scalar_value();
        assert_eq!(
            written,
            DefaultScalarValue::String("2024-02-29".to_string())
        );
    }

    #[test]
    fn values_that_do_not_parse_are_refused() {
        for rejected in ["", "not-a-uuid", "123e4567-e89b-12d3-a456"] {
            assert!(
                Uuid::from_input_value(&text(rejected)).is_err(),
                "{rejected}"
            );
        }
        for rejected in ["", "2024-02-30", "2024-2-3T00:00:00", "29/02/2024"] {
            assert!(
                Date::from_input_value(&text(rejected)).is_err(),
                "{rejected}"
            );
        }
        let number = InputValue::<DefaultScalarValue>::scalar(7);
        assert!(Uuid::from_input_value(&number).is_err());
        assert!(Date::from_input_value(&number).is_err());
    }
}
