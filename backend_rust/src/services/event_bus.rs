//! In-process event bus for the frontend SSE stream.
//!
//! Routes and services publish [`AppEvent`]s (photo added/trashed/updated, job
//! finished, ...) and `GET /api/v1/settings/events` forwards them to every
//! connected client alongside the periodic `status` snapshot. Lagging
//! subscribers simply miss old events (the frontend refetches on reconnect),
//! so publishing never blocks.

use serde_json::{json, Value};
use tokio::sync::broadcast;

/// Capacity of the bus. Events are small, and a client that falls this far
/// behind is better off resyncing than replaying.
const BUS_CAPACITY: usize = 256;

static EVENT_BUS: std::sync::OnceLock<broadcast::Sender<AppEvent>> = std::sync::OnceLock::new();

fn bus() -> &'static broadcast::Sender<AppEvent> {
    EVENT_BUS.get_or_init(|| broadcast::channel(BUS_CAPACITY).0)
}

/// One message pushed to the frontend event bus (`{ type, ...fields }`).
#[derive(Debug, Clone, PartialEq)]
pub struct AppEvent {
    pub kind: &'static str,
    pub payload: Value,
}

impl AppEvent {
    fn new(kind: &'static str, payload: Value) -> Self {
        Self { kind, payload }
    }

    /// The SSE `data:` JSON line.
    pub fn to_json(&self) -> String {
        let mut obj = self.payload.clone();
        if let Some(map) = obj.as_object_mut() {
            map.insert("type".to_string(), json!(self.kind));
        }
        obj.to_string()
    }

    pub fn new_photo(photo: &Value) -> Self {
        Self::new("new_photo", json!({ "photo": photo }))
    }

    pub fn photo_trashed(photo_id: &str) -> Self {
        Self::new("photo_trashed", json!({ "photoId": photo_id }))
    }

    pub fn photo_updated(photo: &Value) -> Self {
        Self::new("photo_updated", json!({ "photo": photo }))
    }

    pub fn job_completed(job_type: &str, photo_id: Option<i64>, status: &str) -> Self {
        Self::new(
            "job_completed",
            json!({ "jobType": job_type, "photoId": photo_id, "status": status }),
        )
    }
}

/// Subscribe to the bus; call before the SSE response starts streaming.
pub fn subscribe() -> broadcast::Receiver<AppEvent> {
    bus().subscribe()
}

/// Publish an event. No subscribers (or a full buffer) is not an error.
pub fn publish(event: AppEvent) {
    let _ = bus().send(event);
}

pub fn publish_new_photo(photo: &Value) {
    publish(AppEvent::new_photo(photo));
}

pub fn publish_photo_trashed(photo_id: &str) {
    publish(AppEvent::photo_trashed(photo_id));
}

pub fn publish_photo_updated(photo: &Value) {
    publish(AppEvent::photo_updated(photo));
}

pub fn publish_job_completed(job_type: &str, photo_id: Option<i64>, status: &str) {
    publish(AppEvent::job_completed(job_type, photo_id, status));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_json_carries_type_and_fields() {
        let event = AppEvent::photo_trashed("42");
        let parsed: Value = serde_json::from_str(&event.to_json()).unwrap();
        assert_eq!(parsed["type"], "photo_trashed");
        assert_eq!(parsed["photoId"], "42");
    }

    #[tokio::test]
    async fn published_events_reach_subscribers() {
        let mut rx = subscribe();
        publish_job_completed("sequential_analysis", Some(7), "completed");
        let event = rx.recv().await.unwrap();
        assert_eq!(event.kind, "job_completed");
        assert_eq!(event.payload["photoId"], 7);
        assert_eq!(event.payload["status"], "completed");
    }
}
