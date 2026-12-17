//! The UI owns only the newest complete snapshot. No task history is kept on disk.
use crate::config::Config;
use async_channel::{Receiver, Sender};
use reqwest::{Client, StatusCode, header, redirect};
use serde::Deserialize;
use std::{sync::Arc, time::Duration};
use tokio::time::sleep;

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Difficulty {
    Easy,
    Medium,
    Hard,
}

#[derive(Deserialize)]
pub struct Task {
    pub id: String,
    pub content: String,
    pub difficulty: Difficulty,
    pub progress: u8,
    pub completed: bool,
    pub model: Option<String>,
    pub thinking_level: Option<String>,
    #[serde(default, deserialize_with = "current_step")]
    pub current_step: Option<String>,
}

fn current_step<'de, D: serde::Deserializer<'de>>(decoder: D) -> Result<Option<String>, D::Error> {
    let Some(raw) = Option::<String>::deserialize(decoder)? else {
        return Ok(None);
    };
    let step = raw.trim();
    if raw
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        || step.chars().count() > 100
    {
        return Err(serde::de::Error::custom("Invalid current step"));
    }
    Ok((!step.is_empty()).then(|| step.to_owned()))
}

#[derive(Deserialize, Default)]
pub struct Snapshot {
    pub tasks: Vec<Task>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Status {
    #[default]
    Connecting,
    Live,
    Offline,
    InvalidFeed,
    Rejected,
    Setup,
    BadConfig,
    Storage,
}

#[derive(Clone, Default)]
pub struct Board {
    pub snapshot: Arc<Snapshot>,
    pub status: Status,
}

pub fn subscribe(config: Result<Config, Status>) -> Receiver<Board> {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let result = match runtime {
            Ok(rt) => rt.block_on(async {
                tokio::select! {
                    _ = tx.closed() => Ok(()),
                    result = follow(&tx, config) => result,
                }
            }),
            Err(_) => Err(Status::Offline),
        };
        if let Err(status) = result {
            let _ = tx.force_send(Board {
                status,
                ..Board::default()
            });
        }
    });
    rx
}

async fn follow(tx: &Sender<Board>, config: Result<Config, Status>) -> Result<(), Status> {
    let config = config?;
    let url = config.endpoint()?;
    let token = config.credential()?;
    let client = Client::builder()
        .redirect(redirect::Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .read_timeout(Duration::from_secs(45))
        .build()
        .map_err(|_| Status::BadConfig)?;
    let mut board = Board::default();
    let mut backoff = 1;
    loop {
        let request = client
            .get(url.clone())
            .bearer_auth(&token)
            .header(header::ACCEPT, "text/event-stream");
        let status = match listen(request, |snapshot| {
            board = Board {
                snapshot: Arc::new(snapshot),
                status: Status::Live,
            };
            let _ = tx.force_send(board.clone());
        })
        .await
        {
            Ok(()) => Status::Offline,
            Err(status) => status,
        };
        if status == Status::Rejected {
            // Authentication is not a transient network outage. Wait for new credentials.
            return Err(status);
        }
        if board.status == Status::Live {
            backoff = 1;
        }
        board.status = status;
        let _ = tx.force_send(board.clone());
        sleep(Duration::from_secs(backoff)).await;
        backoff = (backoff * 2).min(30);
    }
}

async fn listen(
    request: reqwest::RequestBuilder,
    mut publish: impl FnMut(Snapshot),
) -> Result<(), Status> {
    let mut response = request.send().await.map_err(|_| Status::Offline)?;
    match response.status() {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err(Status::Rejected),
        StatusCode::OK => {}
        status if status.is_server_error() => return Err(Status::Offline),
        _ => return Err(Status::InvalidFeed),
    }
    let mime = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if !mime
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .eq_ignore_ascii_case("text/event-stream")
    {
        return Err(Status::InvalidFeed);
    }
    let mut decoder = Decoder::default();
    while let Some(chunk) = response.chunk().await.map_err(|_| Status::Offline)? {
        decoder.push(&chunk, &mut publish)?;
    }
    Ok(())
}

// Parse complete events, not TCP packets: UTF-8 code points and lines can span chunks.
#[derive(Default)]
struct Decoder {
    line: Vec<u8>,
    snapshot: bool,
    data: String,
}

impl Decoder {
    fn push(&mut self, chunk: &[u8], mut publish: impl FnMut(Snapshot)) -> Result<(), Status> {
        for bytes in chunk.split_inclusive(|&b| b == b'\n') {
            if self.line.len() + self.data.len() + bytes.len() > 1024 * 1024 + 128 {
                return Err(Status::InvalidFeed);
            }
            self.line.extend_from_slice(bytes);
            if !self.line.ends_with(b"\n") {
                continue;
            }
            let line = std::str::from_utf8(&self.line)
                .map_err(|_| Status::InvalidFeed)?
                .trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                if self.snapshot {
                    let board: Snapshot =
                        serde_json::from_str(&self.data).map_err(|_| Status::InvalidFeed)?;
                    if board.tasks.len() > 256
                        || board.tasks.iter().any(|t| {
                            t.progress > 100
                                || t.completed != (t.progress == 100)
                                || t.id.is_empty()
                                || t.content.trim().is_empty()
                                || t.content.chars().count() > 512
                                || invalid_label(t.model.as_deref(), 64)
                                || invalid_label(t.thinking_level.as_deref(), 24)
                        })
                    {
                        return Err(Status::InvalidFeed);
                    }
                    publish(board);
                }
                self.snapshot = false;
                self.data.clear();
            } else if let Some((field, value)) = line.split_once(':') {
                let value = value.strip_prefix(' ').unwrap_or(value);
                match field {
                    "event" => self.snapshot = value == "snapshot",
                    "data" => {
                        self.data.push_str(value);
                        self.data.push('\n');
                    }
                    _ => {}
                }
            }
            self.line.clear();
        }
        Ok(())
    }
}

fn invalid_label(label: Option<&str>, max: usize) -> bool {
    label.is_some_and(|value| {
        value.is_empty()
            || value.trim() != value
            || value.chars().count() > max
            || value.chars().any(char::is_control)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_survive_chunk_boundaries_and_heartbeats() {
        let stream = concat!(
            ": keep-alive\r\n\r\nevent: unused\ndata: not-json\n\n",
            "event: snapshot\r\ndata: {\"tasks\":\r\ndata: [",
            "{\"id\":\"t\",\"content\":\"Build 🦀\",\"difficulty\":\"medium\",\"completed\":false,\"progress\":7}]}\r\n\r\n",
            "event:snapshot\ndata:{\"tasks\":[]}\n\n"
        );
        for size in [1, 2, 7, 1024] {
            let mut decoder = Decoder::default();
            let mut updates = Vec::new();
            for part in stream.as_bytes().chunks(size) {
                decoder.push(part, |s| updates.push(s)).unwrap();
            }
            assert_eq!(updates.len(), 2);
            assert_eq!(updates[0].tasks[0].content, "Build 🦀");
            assert!(updates[1].tasks.is_empty());
        }
    }

    #[test]
    fn snapshots_replace_the_entire_list_in_sender_order() {
        let mut decoder = Decoder::default();
        let mut board = Snapshot::default();
        let mut update = |data: &str| {
            decoder
                .push(
                    format!("event: snapshot\ndata: {data}\n\n").as_bytes(),
                    |next| board = next,
                )
                .unwrap();
            board.tasks.iter().map(|t| t.id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(
            update(
                r#"{"tasks":[{"id":"a","content":"Done","progress":100,"completed":true,"difficulty":"easy"},{"id":"b","content":"Active","progress":12,"completed":false,"difficulty":"hard"}]}"#
            ),
            ["a", "b"]
        );
        assert_eq!(
            update(
                r#"{"tasks":[{"id":"c","content":"New","progress":14,"completed":false,"difficulty":"hard"}]}"#
            ),
            ["c"]
        );
        assert!(update(r#"{"tasks":[]}"#).is_empty());
    }

    #[test]
    fn execution_metadata_is_optional_and_preserves_supplied_values() {
        let cases = [
            (serde_json::json!({}), None, None),
            (
                serde_json::json!({"model":null,"thinking_level":null}),
                None,
                None,
            ),
            (
                serde_json::json!({"model":"Astra 6.3"}),
                Some("Astra 6.3"),
                None,
            ),
            (
                serde_json::json!({"thinking_level":"Extra high"}),
                None,
                Some("Extra high"),
            ),
            (
                serde_json::json!({"model":"モデル","thinking_level":"High"}),
                Some("モデル"),
                Some("High"),
            ),
        ];

        for (metadata, model, thinking_level) in cases {
            let mut task = serde_json::json!({
                "id":"a","content":"Review","difficulty":"hard","progress":8,"completed":false
            });
            task.as_object_mut()
                .unwrap()
                .extend(metadata.as_object().unwrap().clone());
            let mut decoder = Decoder::default();
            let frame = format!(
                "event: snapshot\ndata: {}\n\n",
                serde_json::json!({"tasks":[task]})
            );
            let mut snapshot = Snapshot::default();
            decoder
                .push(frame.as_bytes(), |next| snapshot = next)
                .unwrap();
            let task = &snapshot.tasks[0];
            assert_eq!(task.model.as_deref(), model);
            assert_eq!(task.thinking_level.as_deref(), thinking_level);
            assert!(matches!(task.difficulty, Difficulty::Hard));
        }
    }

    #[test]
    fn step_is_optional_single_line_and_can_change_without_progress() {
        let task = serde_json::json!({
            "id":"a","content":"Review","difficulty":"hard","progress":8,"completed":false
        });
        let frame = |step: serde_json::Value| {
            let mut row = task.clone();
            row["current_step"] = step;
            format!(
                "event: snapshot\ndata: {}\n\n",
                serde_json::json!({"tasks":[task,row]})
            )
        };
        let mut decoder = Decoder::default();
        let mut board = Snapshot::default();
        let limit = "\u{1f680}".repeat(100);
        for (step, expected) in [
            (
                serde_json::json!(" Checking tests "),
                Some("Checking tests"),
            ),
            (serde_json::json!(limit), Some(limit.as_str())),
            (serde_json::json!("  "), None),
            (serde_json::Value::Null, None),
        ] {
            decoder
                .push(frame(step).as_bytes(), |next| board = next)
                .unwrap();
            assert!(board.tasks[0].current_step.is_none());
            assert_eq!(board.tasks[1].current_step.as_deref(), expected);
        }
        for invalid in serde_json::json!([
            "a\nb",
            "a\u{2028}b",
            "a\u{2029}b",
            "a\t",
            "a".repeat(101),
            7
        ])
        .as_array()
        .unwrap()
        {
            assert_eq!(
                Decoder::default().push(frame(invalid.clone()).as_bytes(), |_| panic!(
                    "Invalid frame published"
                )),
                Err(Status::InvalidFeed)
            );
        }
    }

    #[test]
    fn execution_metadata_uses_unicode_scalars_and_rejects_invalid_labels() {
        assert!(!invalid_label(Some(&"模".repeat(64)), 64));
        assert!(invalid_label(Some(&"模".repeat(65)), 64));
        assert!(!invalid_label(Some(&"高".repeat(24)), 24));
        assert!(invalid_label(Some(&"高".repeat(25)), 24));
        for value in ["", " ", " High", "High ", "High\nlevel", "Hi\u{7f}gh"] {
            assert!(invalid_label(Some(value), 24));
        }
    }

    #[test]
    fn malformed_snapshot_never_replaces_a_good_one() {
        let mut decoder = Decoder::default();
        for part in [
            b"event:snapshot\ndata:{\"tasks\":[{\"id\":\"a\",\"content\":\"test\",\"difficulty\":\"hard\",\"completed\":true,\"progress\":42}]}\n\n".as_slice(),
            &vec![b'x'; 1024 * 1024 + 129],
        ] {
            assert_eq!(decoder.push(part, |_| panic!("must not publish")), Err(Status::InvalidFeed));
        }
    }
}
