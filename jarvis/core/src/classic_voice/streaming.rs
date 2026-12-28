//! One Classic utterance on a pinned plugin process connection.
use jarvis_plugin_sdk::{json, process::rpc::Peer, streaming_stt as sdk};
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tokio::sync::{mpsc, oneshot, watch};

const QUEUE_BLOCKS: usize = 48;
const BLOCK: usize = sdk::MAX_FRAME_SAMPLES as usize;
const OPEN_TIMEOUT: Duration = Duration::from_secs(2);
const FEED_TIMEOUT: Duration = Duration::from_secs(2);
const END_TIMEOUT: Duration = Duration::from_secs(4);
const CANCEL_TIMEOUT: Duration = Duration::from_millis(500);
static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

enum Input {
    Audio(Vec<i16>),
    End,
}

#[derive(Debug, Eq, PartialEq)]
pub(super) enum Outcome {
    Final(String),
    Wav,
}

pub(super) struct Turn {
    tx: mpsc::Sender<Input>,
    abort: watch::Sender<bool>,
    result: oneshot::Receiver<Result<Outcome, String>>,
    overflow: bool,
}

impl Turn {
    pub(super) fn new(peer: Peer, model: String, language: String) -> Self {
        let (tx, rx) = mpsc::channel(QUEUE_BLOCKS);
        let (abort, mut aborted) = watch::channel(false);
        let (done, result) = oneshot::channel();
        let id = NEXT_SESSION.fetch_add(1, Ordering::Relaxed);
        tokio::spawn(async move {
            let offer = sdk::Open {
                session: id,
                version: sdk::VERSION,
                format: sdk::Format::PcmS16le,
                rate: sdk::RATE,
                channels: 1,
                max_frame_samples: sdk::MAX_FRAME_SAMPLES,
                max_samples: sdk::MAX_SAMPLES,
                model,
                language,
            };
            let outcome = tokio::select! {
                biased;
                _ = aborted.changed() => Err("stream_cancelled".into()),
                value = run(&peer, offer, rx) => value,
            };
            if outcome.is_err() {
                // Best effort on the same process. Never send cancellation to a replacement process.
                let _ = peer
                    .call(
                        sdk::CANCEL,
                        json!(sdk::Cancel { session: id }),
                        CANCEL_TIMEOUT,
                    )
                    .await;
            }
            let _ = done.send(outcome);
        });
        Self {
            tx,
            abort,
            result,
            overflow: false,
        }
    }

    pub(super) fn push(&mut self, pcm: &[i16]) {
        if self.overflow {
            return;
        }
        for block in pcm.chunks(BLOCK) {
            // Reserve before allocating. The Classic actor never waits on IPC.
            match self.tx.try_reserve() {
                Ok(slot) => slot.send(Input::Audio(block.to_vec())),
                Err(mpsc::error::TrySendError::Full(_)) => {
                    self.overflow = true;
                    self.abort.send_replace(true);
                    break;
                }
                // The worker has already produced a terminal result.
                Err(mpsc::error::TrySendError::Closed(_)) => break,
            }
        }
    }

    pub(super) async fn finish(mut self) -> Result<Outcome, String> {
        if self.overflow {
            return Err("stream_queue_overflow".into());
        }
        // An End may wait behind already admitted audio, on the hearing task.
        let _ = self.tx.send(Input::End).await;
        (&mut self.result)
            .await
            .map_err(|_| "stream_disconnected".to_string())?
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.abort.send_replace(true);
    }
}

async fn run(
    peer: &Peer,
    offer: sdk::Open,
    mut input: mpsc::Receiver<Input>,
) -> Result<Outcome, String> {
    let session = offer.session;
    let reply = peer
        .call(sdk::OPEN, json!(offer), OPEN_TIMEOUT)
        .await
        .map_err(|_| "stream_open_failed")?;
    match serde_json::from_value(reply) {
        Ok(sdk::OpenReply::Ready {
            session: id,
            version: sdk::VERSION,
        }) if id == session => {}
        Ok(sdk::OpenReply::Unsupported) => return Ok(Outcome::Wav),
        _ => return Err("stream_invalid_open_reply".into()),
    }

    let mut offset = 0;
    while let Some(block) = input.recv().await {
        match block {
            Input::Audio(pcm) => {
                let frame = sdk::Audio::from_pcm(session, offset, &pcm)?;
                let next = offset + frame.samples;
                let ack = peer
                    .call(sdk::FEED, json!(frame), FEED_TIMEOUT)
                    .await
                    .map_err(|_| "stream_feed_failed")?;
                let ack: sdk::Ack =
                    serde_json::from_value(ack).map_err(|_| "stream_invalid_ack")?;
                if ack.session != session || ack.received != next {
                    return Err("stream_invalid_ack".into());
                }
                if offset == 0 {
                    log::debug!(
                        "Classic streaming STT: provider accepted first PCM frame ({next} samples)"
                    );
                }
                offset = next;
            }
            Input::End => {
                let final_text = peer
                    .call(
                        sdk::END,
                        json!(sdk::End {
                            session,
                            samples: offset
                        }),
                        END_TIMEOUT,
                    )
                    .await
                    .map_err(|_| "stream_end_failed")?;
                let result: sdk::Final =
                    serde_json::from_value(final_text).map_err(|_| "stream_invalid_final")?;
                if result.session != session
                    || result.samples != offset
                    || result.text.len() > sdk::MAX_TEXT_BYTES
                {
                    return Err("stream_invalid_final".into());
                }
                return Ok(Outcome::Final(result.text.trim().to_owned()));
            }
        }
    }
    Err("stream_cancelled".into())
}

#[cfg(all(test, feature = "lua", target_os = "linux"))]
mod process_tests;

#[cfg(test)]
mod fault_tests {
    use super::*;
    use tokio::io::{duplex, split};

    fn pair(handler: jarvis_plugin_sdk::process::rpc::Handler) -> Peer {
        let (h, p) = duplex(32 * 1024);
        let (hr, hw) = split(h);
        let (pr, pw) = split(p);
        let _ = Peer::open(pr, pw, handler);
        Peer::open(
            hr,
            hw,
            Box::new(|_, _, _| Box::pin(async { Err("no callbacks".into()) })),
        )
    }

    #[tokio::test]
    async fn unsupported_before_pcm_selects_wav() {
        let peer = pair(Box::new(|_, method, _| {
            Box::pin(async move {
                assert_eq!(method, sdk::OPEN);
                Ok(json!(sdk::OpenReply::Unsupported))
            })
        }));
        let mut turn = Turn::new(peer, String::new(), String::new());
        turn.push(&[22; 17]);
        assert_eq!(turn.finish().await.unwrap(), Outcome::Wav);
    }

    #[tokio::test]
    async fn old_final_is_discarded_and_cancelled() {
        let (events, mut observed) = mpsc::unbounded_channel();
        let peer = pair(Box::new(move |_, method, params| {
            let events = events.clone();
            Box::pin(async move {
                let session = params["session"].as_u64().unwrap();
                let reply = match method.as_str() {
                    sdk::OPEN => json!(sdk::OpenReply::Ready {
                        session,
                        version: sdk::VERSION
                    }),
                    sdk::FEED => json!(sdk::Ack {
                        session,
                        received: 1
                    }),
                    sdk::END => json!(sdk::Final {
                        session: session + 1,
                        samples: 1,
                        text: "obsolete".into()
                    }),
                    sdk::CANCEL => {
                        let _ = events.send(session);
                        json!(null)
                    }
                    _ => unreachable!(),
                };
                Ok(reply)
            })
        }));
        let mut turn = Turn::new(peer, String::new(), String::new());
        turn.push(&[22]);
        assert_eq!(turn.finish().await.unwrap_err(), "stream_invalid_final");
        assert!(observed.try_recv().is_ok());
    }

    #[tokio::test]
    async fn final_after_cancel_cannot_complete_the_next_turn() {
        let release_final = std::sync::Arc::new(tokio::sync::Notify::new());
        let (events, mut observed) = mpsc::unbounded_channel();
        let peer = pair(Box::new({
            let release_final = release_final.clone();
            move |_, method, params| {
                let release_final = release_final.clone();
                let events = events.clone();
                Box::pin(async move {
                    let session = params["session"].as_u64().unwrap();
                    let reply = match method.as_str() {
                        sdk::OPEN => json!(sdk::OpenReply::Ready {
                            session,
                            version: sdk::VERSION,
                        }),
                        sdk::FEED => json!(sdk::Ack {
                            session,
                            received: params["samples"].as_u64().unwrap() as u32,
                        }),
                        sdk::END => {
                            let samples = params["samples"].as_u64().unwrap() as u32;
                            if samples == 1 {
                                events.send(sdk::END).unwrap();
                                release_final.notified().await;
                                events.send("late_final").unwrap();
                            }
                            json!(sdk::Final {
                                session,
                                samples,
                                text: if samples == 1 { "obsolete" } else { "current" }.into(),
                            })
                        }
                        sdk::CANCEL => {
                            events.send(sdk::CANCEL).unwrap();
                            json!(null)
                        }
                        _ => unreachable!(),
                    };
                    Ok(reply)
                })
            }
        }));

        tokio::time::timeout(Duration::from_secs(8), async {
            let mut first = Turn::new(peer.clone(), String::new(), String::new());
            first.push(&[1]);
            let finalizing = tokio::spawn(first.finish());
            assert_eq!(observed.recv().await, Some(sdk::END));
            finalizing.abort();
            assert!(finalizing.await.unwrap_err().is_cancelled());
            assert_eq!(observed.recv().await, Some(sdk::CANCEL));

            let mut next = Turn::new(peer, String::new(), String::new());
            next.push(&[2, 3]);
            release_final.notify_one();
            assert_eq!(observed.recv().await, Some("late_final"));
            assert_eq!(
                next.finish().await.unwrap(),
                Outcome::Final("current".into())
            );
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn producer_never_waits_for_a_saturated_queue() {
        let peer = pair(Box::new(|_, _, _| Box::pin(std::future::pending())));
        let mut turn = Turn::new(peer, String::new(), String::new());
        for _ in 0..=QUEUE_BLOCKS {
            turn.push(&[1]);
        }
        assert_eq!(turn.finish().await.unwrap_err(), "stream_queue_overflow");
    }
}
