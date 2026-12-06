//! Blocks Discord's analytics and client metrics at the request layer.
//!
//! The science and metrics toggles are the local plugin's own; the
//! badge-tracking exception is ported from Vencord/Equicord's NoTrack, which
//! still lets game and stream events through so quest and activity badges
//! keep tracking progress. Sentry crash reporting does not ride Discord's
//! API session, so it is out of reach here and not blocked.

use std::cell::RefCell;

use exports::sunbird::plugin::discord_write_handler::RequestVerdict;
use sunbird::plugin::{
   discord::{
      Endpoint,
      Interceptor,
      Method,
      Pattern,
      Request,
      Route,
   },
   discord_write::intercept_requests,
   entities::Body,
   json::{
      Kind,
      Value,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "science",
      title = "Block analytics events",
      description = "POST /science, Discord's batched usage events",
      default = true
   )]
   science: bool,
   #[setting(
      key = "metrics",
      title = "Block client metrics",
      description = "POST /metrics/v2, performance and error counters",
      default = true
   )]
   metrics: bool,
   #[setting(
      key = "badge",
      title = "Allow badge tracking",
      description = "Still send the science events badges need, like launch_game and stream started (only matters while analytics blocking is on)",
      default = true
   )]
   badge: bool,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Science,
   Metrics,
}

thread_local! {
   static HOOKS: RefCell<Vec<Interceptor>> = const { RefCell::new(Vec::new()) };
}

/// The events NoTrack lets through for badges: games played and streams
/// started, excluding watching someone else's stream.
fn is_badge_event(event: &Value) -> bool {
   let ty = event.get("type").and_then(|value| value.text());
   match ty.as_deref() {
      Some("launch_game" | "running_game_heartbeat") => true,
      Some("media_session_joined" | "video_stream_started" | "video_stream_ended") => {
         let props = event.get("properties");
         let nested = |key: &str| {
            props
               .as_ref()
               .and_then(|props| props.get(key))
               .or_else(|| event.get(key))
               .and_then(|value| value.text())
         };
         nested("context").as_deref() == Some("stream")
            && nested("participant_type").as_deref() != Some("receiver")
      },
      _ => false,
   }
}

/// Drops a science batch, keeping it whole when every event is a badge
/// event and filtering it down to badge events when they are mixed.
fn science_verdict(body: &Body, allow_badge: bool) -> RequestVerdict {
   let Some(mut root) = body.json() else {
      return RequestVerdict::Drop;
   };
   let (events, bare) = match root.kind() {
      Kind::Array => (root.items(), true),
      Kind::Object => match root.get("events") {
         Some(events) if events.kind() == Kind::Array => (events.items(), false),
         _ => return RequestVerdict::Drop,
      },
      _ => return RequestVerdict::Drop,
   };
   if events.is_empty() || !allow_badge {
      return RequestVerdict::Drop;
   }
   let kept: Vec<&Value> = events.iter().filter(|event| is_badge_event(event)).collect();
   if kept.is_empty() {
      return RequestVerdict::Drop;
   }
   if kept.len() == events.len() {
      return RequestVerdict::Keep;
   }
   let joined = kept
      .iter()
      .map(|event| event.to_text())
      .collect::<Vec<_>>()
      .join(",");
   if bare {
      RequestVerdict::Replace(format!("[{joined}]"))
   } else if root.set("events", &format!("[{joined}]")) {
      RequestVerdict::Replace(root.to_text())
   } else {
      RequestVerdict::Drop
   }
}

struct NoTelemetry;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [discord_write],
   description: "Blocks Discord's analytics events and client metrics. Port of Vencord NoTrack.",
   version: "0.2.0",
   author: "Toxin.Zero, Fluxenite",
   badge: "Port",
)]
impl Plugin for NoTelemetry {
   async fn init() -> Result<(), String> {
      let hooks = [(Hook::Science, "/science"), (Hook::Metrics, "/metrics/v2")]
         .map(|(hook, path)| {
            intercept_requests(hook.into(), &Route {
               method:   Some(Method::Post),
               endpoint: Endpoint::Path(Pattern {
                  prefix: path.to_owned(),
                  suffix: None,
               }),
            })
         });
      HOOKS.set(hooks.into());
      Ok(())
   }

   fn discord_request(tag: Hook, _request: Request, body: &Body) -> RequestVerdict {
      let options = Options::load();
      match tag {
         Hook::Science if options.science => science_verdict(body, options.badge),
         Hook::Science => RequestVerdict::Keep,
         Hook::Metrics => {
            if options.metrics {
               RequestVerdict::Drop
            } else {
               RequestVerdict::Keep
            }
         },
      }
   }
}
