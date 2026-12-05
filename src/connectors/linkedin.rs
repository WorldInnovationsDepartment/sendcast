//! Placeholder until its connector group is implemented.

use async_trait::async_trait;
use serde_json::{Value, json};

use super::*;

#[derive(Default)]
pub struct LinkedIn {
    _todo: (),
}

#[async_trait]
impl Connector for LinkedIn {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "linkedin".into(),
            name: "LinkedIn".into(),
            summary: "not implemented yet".into(),
            login: LoginKind::Credentials,
            login_fields: vec![Field::new("token", "Token", FieldKind::Secret, true, "")],
            oauth: None,
            text: TextRules { max: 1, counting: Counting::Chars, required: false },
            media: MediaRules::none(),
            thread: None,
            processing_timeout_secs: 1,
            options_schema: options_schema::<NoOptions>(),
            account_settings: vec![],
            setup_steps: vec!["-".into()],
            guide: "-".into(),
        }
    }
    async fn check(&self, _h: &reqwest::Client, _a: &AccountView, _s: &Value) -> Result<(), ConnectorError> {
        let _ = json!({});
        Err(ConnectorError::unknown("not implemented"))
    }
    async fn publish(&self, _cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        Err(ConnectorError::unknown("not implemented"))
    }
}
