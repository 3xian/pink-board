use std::{collections::HashSet, fmt, marker::PhantomData, sync::Arc};

use serde::{Deserialize, Serialize};

const MAX_TASKS: usize = 256;
pub const SNAPSHOT_LIMIT: usize = 1024 * 1024;

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Difficulty {
    Easy,
    Medium,
    Hard,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Task {
    id: String,
    content: String,
    difficulty: Difficulty,
    progress: u8,
    completed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking_level: Option<String>,
}

impl Task {
    fn validate(&self) -> Result<(), &'static str> {
        if matches!(self.id.as_str(), "." | "..")
            || !(1..=128).contains(&self.id.len())
            || !self
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._:-".contains(&c))
        {
            return Err("id must match [a-zA-Z0-9._:-]{1,128} and cannot be . or ..");
        }
        if self.content.trim().is_empty()
            || self.content.chars().count() > 512
            || self
                .content
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        {
            return Err("content must be nonblank text of up to 512 characters");
        }
        if self.progress > 100 || self.completed != (self.progress == 100) {
            return Err("progress must be 0..100; completed must equal (progress == 100)");
        }
        if self.model.as_deref().is_some_and(|s| !valid_label(s, 64)) {
            return Err(
                "model must be trimmed text of 1 to 64 characters with no control characters",
            );
        }
        if self
            .thinking_level
            .as_deref()
            .is_some_and(|s| !valid_label(s, 24))
        {
            return Err(
                "thinking_level must be trimmed text of 1 to 24 characters with no control characters",
            );
        }
        Ok(())
    }
}

fn valid_label(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.trim() == value
        && value.chars().count() <= max
        && !value.chars().any(char::is_control)
}

// Serde's struct visitor also accepts arrays. Require named object fields so
// tuple-like input (including [ [] ]) cannot accidentally clear the board.
#[derive(Serialize, PartialEq, Eq)]
#[serde(transparent)]
pub struct JsonObject<T>(pub T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for JsonObject<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjectVisitor<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for ObjectVisitor<T> {
            type Value = JsonObject<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                map: A,
            ) -> Result<Self::Value, A::Error> {
                T::deserialize(serde::de::value::MapAccessDeserializer::new(map)).map(JsonObject)
            }
        }

        deserializer.deserialize_map(ObjectVisitor(PhantomData))
    }
}

#[derive(Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    tasks: Vec<JsonObject<Task>>,
}

impl Snapshot {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.tasks.len() > MAX_TASKS {
            return Err("tasks must contain at most 256 items");
        }
        let mut ids = HashSet::with_capacity(self.tasks.len());
        for JsonObject(task) in &self.tasks {
            task.validate()?;
            if !ids.insert(&task.id) {
                return Err("task ids must be unique");
            }
        }
        Ok(())
    }

    pub fn encode(&self) -> serde_json::Result<Arc<str>> {
        Ok(serde_json::to_string(self)?.into())
    }
}
