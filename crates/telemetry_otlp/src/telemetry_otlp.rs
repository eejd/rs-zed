//! Converts batches of Zed telemetry events into an OTLP/HTTP JSON logs request
//! (`POST /v1/logs`, `Content-Type: application/json`).
//!
//! Each event becomes one log record whose body is the event type and whose attributes are
//! the event's properties. Identifiers (system, installation and user ids, staff flag) are
//! left out unless asked for.

use serde_json::{Value, json};
use telemetry_events::{Event, EventRequestBody};

/// The path an OTLP/HTTP collector serves log exports on.
pub const LOGS_PATH: &str = "/v1/logs";

/// Builds the OTLP JSON payload for one batch.
///
/// Events only carry their offset from the first event of the batch, so absolute times are
/// reconstructed from `now_unix_nanos`, the time the batch is sent: the newest event gets
/// `now`, older events are earlier by the difference in their offsets.
pub fn logs_payload(body: &EventRequestBody, include_ids: bool, now_unix_nanos: u64) -> Value {
    let newest_offset_ms = body
        .events
        .iter()
        .map(|event| event.milliseconds_since_first_event)
        .max()
        .unwrap_or(0);

    let log_records = body
        .events
        .iter()
        .map(|wrapper| {
            let Event::Flexible(event) = &wrapper.event;
            let age_ms = (newest_offset_ms - wrapper.milliseconds_since_first_event).max(0) as u64;
            let time = now_unix_nanos
                .saturating_sub(age_ms.saturating_mul(1_000_000))
                .to_string();

            let mut properties: Vec<_> = event.event_properties.iter().collect();
            properties.sort_by(|a, b| a.0.cmp(b.0));
            let mut attributes = vec![string_attribute("event.name", &event.event_type)];
            if include_ids {
                attributes.push(attribute("zed.signed_in", json!(wrapper.signed_in)));
            }
            attributes.extend(
                properties
                    .into_iter()
                    .filter_map(|(key, value)| attribute_value(value).map(|v| key_value(key, v))),
            );

            json!({
                "timeUnixNano": time,
                "observedTimeUnixNano": time,
                "severityNumber": 9,
                "severityText": "INFO",
                "body": { "stringValue": event.event_type },
                "attributes": attributes,
            })
        })
        .collect::<Vec<_>>();

    let mut resource = vec![
        string_attribute("service.name", "zed"),
        string_attribute("service.version", &body.app_version),
        string_attribute("os.name", &body.os_name),
        string_attribute("host.arch", &body.architecture),
    ];
    let optional = [
        ("os.version", &body.os_version),
        ("deployment.environment.name", &body.release_channel),
        ("session.id", &body.session_id),
        ("zed.desktop_environment", &body.desktop_environment),
    ];
    for (key, value) in optional {
        if let Some(value) = value {
            resource.push(string_attribute(key, value));
        }
    }
    if include_ids {
        let ids = [
            ("zed.system_id", &body.system_id),
            ("zed.installation_id", &body.installation_id),
            ("zed.metrics_id", &body.metrics_id),
        ];
        for (key, value) in ids {
            if let Some(value) = value {
                resource.push(string_attribute(key, value));
            }
        }
        if let Some(is_staff) = body.is_staff {
            resource.push(attribute("zed.is_staff", json!(is_staff)));
        }
    }

    json!({
        "resourceLogs": [{
            "resource": { "attributes": resource },
            "scopeLogs": [{
                "scope": { "name": "zed.telemetry" },
                "logRecords": log_records,
            }],
        }],
    })
}

fn key_value(key: &str, value: Value) -> Value {
    json!({ "key": key, "value": value })
}

fn string_attribute(key: &str, value: &str) -> Value {
    key_value(key, json!({ "stringValue": value }))
}

fn attribute(key: &str, value: Value) -> Value {
    key_value(key, attribute_value(&value).unwrap_or(Value::Null))
}

/// An OTLP `AnyValue` for a JSON value. `null` has no representation and is omitted.
fn attribute_value(value: &Value) -> Option<Value> {
    Some(match value {
        Value::Null => return None,
        Value::Bool(value) => json!({ "boolValue": value }),
        Value::Number(number) => match number.as_i64() {
            // 64-bit integers are strings in the protobuf JSON mapping.
            Some(int) => json!({ "intValue": int.to_string() }),
            None => json!({ "doubleValue": number.as_f64().unwrap_or_default() }),
        },
        Value::String(value) => json!({ "stringValue": value }),
        Value::Array(values) => json!({
            "arrayValue": { "values": values.iter().filter_map(attribute_value).collect::<Vec<_>>() }
        }),
        Value::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            json!({
                "kvlistValue": {
                    "values": entries
                        .into_iter()
                        .filter_map(|(key, value)| attribute_value(value).map(|v| key_value(key, v)))
                        .collect::<Vec<_>>()
                }
            })
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use telemetry_events::{EventWrapper, FlexibleEvent};

    fn event(event_type: &str, offset_ms: i64, properties: Value) -> EventWrapper {
        let event_properties: HashMap<String, Value> = serde_json::from_value(properties).unwrap();
        EventWrapper {
            signed_in: true,
            milliseconds_since_first_event: offset_ms,
            event: Event::Flexible(FlexibleEvent {
                event_type: event_type.into(),
                event_properties,
            }),
        }
    }

    fn batch(events: Vec<EventWrapper>) -> EventRequestBody {
        EventRequestBody {
            system_id: Some("system-1".into()),
            installation_id: Some("install-1".into()),
            session_id: Some("session-1".into()),
            metrics_id: Some("metrics-1".into()),
            is_staff: Some(false),
            app_version: "1.2.3".into(),
            os_name: "macOS".into(),
            os_version: Some("15".into()),
            desktop_environment: None,
            architecture: "aarch64".into(),
            release_channel: Some("Dev".into()),
            events,
        }
    }

    fn resource_attributes(payload: &Value) -> &Vec<Value> {
        payload["resourceLogs"][0]["resource"]["attributes"]
            .as_array()
            .unwrap()
    }

    fn records(payload: &Value) -> &Vec<Value> {
        payload["resourceLogs"][0]["scopeLogs"][0]["logRecords"]
            .as_array()
            .unwrap()
    }

    fn find<'a>(attributes: &'a [Value], key: &str) -> Option<&'a Value> {
        attributes
            .iter()
            .find(|attribute| attribute["key"] == key)
            .map(|attribute| &attribute["value"])
    }

    #[test]
    fn identifiers_are_stripped_by_default() {
        let body = batch(vec![event("Edit", 0, json!({}))]);
        let payload = logs_payload(&body, false, 1_000_000_000);
        let text = payload.to_string();
        for secret in ["system-1", "install-1", "metrics-1", "zed.is_staff"] {
            assert!(!text.contains(secret), "{secret} leaked: {text}");
        }
        // The per-launch session id is kept: it only groups events of one run.
        assert_eq!(
            find(resource_attributes(&payload), "session.id"),
            Some(&json!({ "stringValue": "session-1" }))
        );
        assert!(
            find(
                &records(&payload)[0]["attributes"].as_array().unwrap(),
                "zed.signed_in"
            )
            .is_none()
        );
    }

    #[test]
    fn identifiers_are_included_on_request() {
        let body = batch(vec![event("Edit", 0, json!({}))]);
        let payload = logs_payload(&body, true, 1_000_000_000);
        let resource = resource_attributes(&payload);
        assert_eq!(
            find(resource, "zed.installation_id"),
            Some(&json!({ "stringValue": "install-1" }))
        );
        assert_eq!(
            find(resource, "zed.system_id"),
            Some(&json!({ "stringValue": "system-1" }))
        );
        assert_eq!(
            find(resource, "zed.metrics_id"),
            Some(&json!({ "stringValue": "metrics-1" }))
        );
        assert_eq!(
            find(resource, "zed.is_staff"),
            Some(&json!({ "boolValue": false }))
        );
    }

    #[test]
    fn events_become_log_records_with_reconstructed_times() {
        let body = batch(vec![
            event("First", 0, json!({})),
            event("Last", 1500, json!({})),
        ]);
        let payload = logs_payload(&body, false, 10_000_000_000);
        let records = records(&payload);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0]["body"], json!({ "stringValue": "First" }));
        // The newest event is stamped `now`; the first one 1.5 s earlier.
        assert_eq!(records[1]["timeUnixNano"], "10000000000");
        assert_eq!(records[0]["timeUnixNano"], "8500000000");
        assert_eq!(records[0]["severityNumber"], 9);
        assert_eq!(
            find(records[0]["attributes"].as_array().unwrap(), "event.name"),
            Some(&json!({ "stringValue": "First" }))
        );
    }

    #[test]
    fn property_values_map_to_any_values() {
        let body = batch(vec![event(
            "Props",
            0,
            json!({
                "text": "hello",
                "flag": true,
                "count": 7,
                "ratio": 0.5,
                "nothing": null,
                "list": ["a", 1],
                "nested": { "inner": false },
            }),
        )]);
        let payload = logs_payload(&body, false, 1);
        let attributes = records(&payload)[0]["attributes"].as_array().unwrap();
        assert_eq!(
            find(attributes, "text"),
            Some(&json!({ "stringValue": "hello" }))
        );
        assert_eq!(
            find(attributes, "flag"),
            Some(&json!({ "boolValue": true }))
        );
        assert_eq!(find(attributes, "count"), Some(&json!({ "intValue": "7" })));
        assert_eq!(
            find(attributes, "ratio"),
            Some(&json!({ "doubleValue": 0.5 }))
        );
        assert!(find(attributes, "nothing").is_none());
        assert_eq!(
            find(attributes, "list"),
            Some(
                &json!({ "arrayValue": { "values": [{ "stringValue": "a" }, { "intValue": "1" }] } })
            )
        );
        assert_eq!(
            find(attributes, "nested"),
            Some(
                &json!({ "kvlistValue": { "values": [{ "key": "inner", "value": { "boolValue": false } }] } })
            )
        );
    }
}
