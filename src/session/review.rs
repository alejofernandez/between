//! What a review session accepts (ADR 0042): the request, its limits, and the
//! report. No limit depends on what the page does.
use super::diff_wire::{VERSION, selection, valid_generation};
use crate::diff::MAX_LINES;
use serde::de::{Deserialize, Deserializer, MapAccess, Visitor, value::MapAccessDeserializer};
use std::fmt;

pub(crate) mod report;

/// Bytes of the request body, only for the route of the review.
pub(crate) const MAX_BODY: usize = 64 * 1024;
/// Comments on lines in one request.
pub(crate) const MAX_COMMENTS: usize = 100;
/// Bytes of one comment, also of the general one.
pub(crate) const MAX_TEXT: usize = 4000;
/// Lines in the range of one comment.
pub(crate) const MAX_RANGE: usize = 200;
/// Refused requests with the right token and scope. The last ends the session.
pub(crate) const MAX_REFUSALS: u8 = 5;

/// The names of the endpoints as the person gave them, as raw bytes.
#[derive(Clone, Default)]
pub struct EndpointNames {
    pub base: Vec<u8>,
    pub target: Vec<u8>,
}

/// Why the backend did not take a review.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewError {
    /// No active session with this token and the scope.
    Denied,
    /// The comparison is in use. This is not counted as a refused request.
    Busy,
    /// The request is wrong, and was counted.
    Refused,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    v: u32,
    resource: String,
    generation: u64,
    comments: Vec<Object<Comment>>,
    /// Always there. `null` means that there is no general comment.
    #[serde(deserialize_with = "Option::deserialize")]
    general: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Comment {
    file_id: String,
    side: Side,
    first: usize,
    last: usize,
    text: String,
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Side {
    Old,
    New,
}

/// Serde also reads a struct from a positional array. Only an object is allowed.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OnlyMap<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for OnlyMap<T> {
            type Value = Object<T>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }
        deserializer.deserialize_map(OnlyMap(std::marker::PhantomData))
    }
}

/// One comment whose form is right. Whether its file, side and lines exist is
/// decided with the captured comparison.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Position {
    pub(crate) file: usize,
    pub(crate) side: report::Side,
    pub(crate) first: usize,
    pub(crate) last: usize,
    pub(crate) text: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Review {
    pub(crate) resource: String,
    pub(crate) generation: u64,
    /// In the order of the files and lines.
    pub(crate) comments: Vec<Position>,
    pub(crate) general: Option<String>,
}

fn valid_text(text: &str) -> bool {
    text.len() <= MAX_TEXT && !text.trim().is_empty()
}

/// Read the whole request, or nothing of it.
pub(crate) fn parse(body: &[u8]) -> Option<Review> {
    if body.len() > MAX_BODY {
        return None;
    }
    let Object(request) = serde_json::from_slice::<Object<Envelope>>(body).ok()?;
    if request.v != VERSION
        || !valid_generation(request.generation)
        || request.comments.len() > MAX_COMMENTS
        || !request.general.as_deref().is_none_or(valid_text)
    {
        return None;
    }
    let mut comments = Vec::with_capacity(request.comments.len());
    for Object(comment) in request.comments {
        let Comment {
            file_id,
            side,
            first,
            last,
            text,
        } = comment;
        let range = 1..=MAX_LINES;
        if !range.contains(&first)
            || !range.contains(&last)
            || last < first
            || last - first >= MAX_RANGE
            || !valid_text(&text)
        {
            return None;
        }
        comments.push(Position {
            file: selection(&file_id)?,
            side: match side {
                Side::Old => report::Side::Old,
                Side::New => report::Side::New,
            },
            first,
            last,
            text,
        });
    }
    comments.sort_by_key(|comment| {
        let new = comment.side == report::Side::New;
        (comment.file, comment.first, comment.last, new)
    });
    Some(Review {
        resource: request.resource,
        generation: request.generation,
        comments,
        general: request.general,
    })
}

#[cfg(test)]
mod tests;
