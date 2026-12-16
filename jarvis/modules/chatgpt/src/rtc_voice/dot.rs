//! Optional ChatGPT Dot calls. Based on the protocol in YaJarvis #122
//! (RakhimovY/agent-bridge). Use only the currently selected ChatGPT account.
use reqwest::{RequestBuilder, Response};
use std::time::Duration;

fn segment(s: &str) -> bool {
    (1..=128).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

pub(super) fn root(account: &str, id: &str) -> Result<(String, String), String> {
    let (owner, dot) = id.split_once('~').unwrap_or((account, id));
    if !segment(owner) || !segment(dot) { return Err("Неверный ID Dot".into()); }
    Ok((owner.to_owned(), format!("https://chatgpt.com/backend-api/tbo/{owner}~{dot}/voice/calls")))
}

fn location(root: &str, value: &str) -> Option<String> {
    let path = value.strip_prefix("https://chatgpt.com").unwrap_or(value);
    let id = path.strip_prefix("/v1/realtime/calls/").or_else(|| {
        path.strip_prefix(root.strip_prefix("https://chatgpt.com")?)?.strip_prefix('/')
    })?;
    segment(id).then(|| format!("{root}/{id}"))
}

pub(super) struct Call {
    attach: Option<RequestBuilder>,
    stop: Option<RequestBuilder>,
    attach_task: Option<tokio::task::JoinHandle<()>>,
}

impl Call {
    pub(super) fn bind(root: &str, response: &Response, post: impl Fn(&str) -> RequestBuilder) -> Result<Self, String> {
        let path = response.headers().get("location").and_then(|v| v.to_str().ok())
            .and_then(|v| location(root, v)).ok_or("Dot не подтвердил адрес звонка")?;
        Ok(Self {
            attach: Some(post(&format!("{path}/attach")).timeout(Duration::from_secs(12))),
            stop: Some(post(&format!("{path}/stop")).timeout(Duration::from_secs(4))),
            attach_task: None,
        })
    }

    async fn send_attach(request: RequestBuilder) -> Result<(), String> {
        let response = request.body("").send().await.map_err(|_| "Нет связи с Dot")?;
        if !response.status().is_success() {
            return Err(format!("Dot не подключён (HTTP {})", response.status().as_u16()));
        }
        Ok(())
    }

    pub(super) fn spawn_attach<F, Fut>(&mut self, on_done: F)
    where
        F: FnOnce(Result<(), String>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        let Some(request) = self.attach.take() else { return; };
        self.attach_task = Some(tokio::spawn(async move {
            let res = Self::send_attach(request).await;
            on_done(res).await;
        }));
    }

    pub(super) async fn close(&mut self) {
        self.attach.take();
        if let Some(task) = self.attach_task.take() {
            let _ = task.await;
        }
        if let Some(request) = self.stop.take() {
            let _ = request.body("").send().await;
        }
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        self.attach.take();
        let attach_task = self.attach_task.take();
        if let Some(request) = self.stop.take() && let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                if let Some(task) = attach_task {
                    let _ = task.await;
                }
                let _ = request.body("").send().await;
            });
        }
    }
}

#[test]
fn dot_call_stays_with_selected_profile() {
    let (owner, base) = root("mine", "room-2").unwrap();
    assert_eq!(owner, "mine");
    assert_eq!(root("mine", "mine~room-2").unwrap(), (owner, base.clone()));
    assert_eq!(
        root(
            "acc-uuid-1234",
            "f32ca0b6f320554905a1d07513172daf999ce70a9f116dd7c7a8ff3c82d7dfca~6b10f0a15ec0819fa0245ec15fbc0898",
        )
        .unwrap(),
        (
            "f32ca0b6f320554905a1d07513172daf999ce70a9f116dd7c7a8ff3c82d7dfca".to_string(),
            "https://chatgpt.com/backend-api/tbo/f32ca0b6f320554905a1d07513172daf999ce70a9f116dd7c7a8ff3c82d7dfca~6b10f0a15ec0819fa0245ec15fbc0898/voice/calls".to_string(),
        )
    );
    for id in ["", "a/b", "a~b~c", "../a", "foo?x"] { assert!(root("mine", id).is_err()); }
    for path in ["/v1/realtime/calls/one", "/backend-api/tbo/mine~room-2/voice/calls/one"] {
        assert_eq!(location(&base, path), Some(format!("{base}/one")));
    }
    assert!(location(&base, "/backend-api/tbo/mine~other/voice/calls/one").is_none());
}
