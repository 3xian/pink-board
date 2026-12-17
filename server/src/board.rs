use std::{
    collections::HashSet,
    fmt,
    marker::PhantomData,
    sync::{Arc, Mutex},
};

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

const DOT_PREFIX: &str = "dot:";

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
    #[serde(skip_serializing_if = "Option::is_none")]
    current_step: Option<String>,
}

impl Task {
    fn validate_and_normalize(&mut self) -> Result<(), &'static str> {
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
        if let Some(raw) = self.current_step.as_deref() {
            let step = raw.trim();
            if raw
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
                || step.chars().count() > 100
            {
                return Err(
                    "current_step must be a single line of up to 100 characters with no controls",
                );
            }
            self.current_step = (!step.is_empty()).then(|| step.to_owned());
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
    pub fn validate_and_normalize(&mut self) -> Result<(), &'static str> {
        if self.tasks.len() > MAX_TASKS {
            return Err("tasks must contain at most 256 items");
        }
        let mut ids = HashSet::with_capacity(self.tasks.len());
        for JsonObject(task) in &mut self.tasks {
            task.validate_and_normalize()?;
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

#[derive(Clone, Copy)]
pub enum Source {
    Legacy,
    Dot,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReplaceError {
    Scope,
    Capacity,
    Encode,
}

#[derive(Default)]
struct LatestSources {
    legacy: Snapshot,
    dot: Snapshot,
}

#[derive(Serialize)]
struct VisibleSnapshot<'a> {
    tasks: Vec<&'a JsonObject<Task>>,
}

fn combined(legacy: &Snapshot, dot: &Snapshot) -> serde_json::Result<Option<Arc<str>>> {
    let tasks = legacy.tasks.iter().chain(&dot.tasks).collect::<Vec<_>>();
    if tasks.len() > MAX_TASKS {
        return Ok(None);
    }
    let json = serde_json::to_string(&VisibleSnapshot { tasks })?;
    Ok((json.len() <= SNAPSHOT_LIMIT).then(|| Arc::from(json)))
}

/// Store one latest list per source. Serialize commit and broadcast together,
/// so a concurrent replacement cannot publish a stale merge.
pub struct Board {
    scoped: bool,
    sources: Mutex<LatestSources>,
    latest: watch::Sender<Arc<str>>,
}

impl Board {
    pub fn new(scoped: bool) -> serde_json::Result<Self> {
        Ok(Self {
            scoped,
            sources: Mutex::new(LatestSources::default()),
            latest: watch::Sender::new(Snapshot::default().encode()?),
        })
    }

    pub fn snapshot(&self) -> Arc<str> {
        self.latest.borrow().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<Arc<str>> {
        self.latest.subscribe()
    }

    fn publish(&self, json: Arc<str>) {
        self.latest.send_if_modified(|current| {
            if *current == json {
                return false;
            }
            *current = json;
            true
        });
    }

    pub fn replace(
        &self,
        snapshot: Snapshot,
        source: Source,
    ) -> Result<Option<Arc<str>>, ReplaceError> {
        if self.scoped
            && snapshot.tasks.iter().any(|t| {
                let id = &t.0.id;
                match source {
                    Source::Legacy => id.starts_with(DOT_PREFIX),
                    Source::Dot => !id
                        .strip_prefix(DOT_PREFIX)
                        .is_some_and(|suffix| !suffix.is_empty()),
                }
            })
        {
            return Err(ReplaceError::Scope);
        }

        match source {
            Source::Legacy => {
                let json = snapshot.encode().map_err(|_| ReplaceError::Encode)?;
                if !self.scoped {
                    self.publish(json.clone());
                    return Ok(Some(json));
                }
                let mut state = self.sources.lock().unwrap();
                let visible = combined(&snapshot, &state.dot)
                    .map_err(|_| ReplaceError::Encode)?
                    .unwrap_or_else(|| json.clone());
                state.legacy = snapshot;
                self.publish(visible);
                Ok(Some(json))
            }
            Source::Dot => {
                if !self.scoped {
                    return Err(ReplaceError::Scope);
                }
                let mut state = self.sources.lock().unwrap();
                let visible = combined(&state.legacy, &snapshot)
                    .map_err(|_| ReplaceError::Encode)?
                    .ok_or(ReplaceError::Capacity)?;
                state.dot = snapshot;
                self.publish(visible);
                Ok(None)
            }
        }
    }
}
