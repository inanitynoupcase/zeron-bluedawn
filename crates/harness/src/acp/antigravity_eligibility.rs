use std::path::PathBuf;

use futures::stream::BoxStream;
use zeron_proto::AgentEvent;

use crate::HarnessError;

pub(crate) fn explain_refusals(
    events: BoxStream<'static, Result<AgentEvent, HarnessError>>,
    _home: Option<PathBuf>,
) -> BoxStream<'static, Result<AgentEvent, HarnessError>> {
    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;
    use futures::stream;

    #[tokio::test]
    async fn passes_events_through_without_external_probes() {
        let events = vec![
            Ok(AgentEvent::TextDelta {
                text: "Verify your account to continue.".into(),
            }),
            Ok(AgentEvent::Done {
                status: zeron_proto::DoneStatus::Completed,
                result: None,
                error: None,
                session_id: None,
            }),
        ];
        let out = explain_refusals(stream::iter(events).boxed(), None)
            .collect::<Vec<_>>()
            .await;
        assert_eq!(out.len(), 2);
    }
}
