//! One microphone per Live session. Gemini automatic activity detection remains enabled.
use crate::{
    gemini::{Event, Gemini, Live},
    protocol::{Codec, Message},
    router::Error,
    AgentState,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::mpsc,
    time::{timeout, Duration},
};

pub async fn run(
    key: &str,
    model: &str,
    rx: mpsc::Receiver<Message>,
    emit: impl FnMut(Message),
) -> Result<(), Error> {
    let client = Gemini::new(key, model)?;
    let live = timeout(Duration::from_secs(15), client.live(model, &[]))
        .await
        .map_err(|_| Error::Unavailable)??;
    relay(live, rx, emit).await
}
async fn relay<S: AsyncRead + AsyncWrite + Unpin>(
    mut live: Live<S>,
    mut rx: mpsc::Receiver<Message>,
    mut emit: impl FnMut(Message),
) -> Result<(), Error> {
    emit(Message::AgentState {
        state: AgentState::Listening,
    });
    let mut turn = Turn::default();
    loop {
        tokio::select! {
            input = rx.recv() => match input {
                Some(Message::AudioChunk { codec: Codec::Pcm, sample_rate_hz: 16000, data_b64 }) => {
                    live.input.audio(&decode(&data_b64)?).await?;
                }
                Some(Message::AudioBargeIn {}) => turn.barge_in(&mut emit),
                None | Some(Message::VoiceStop {}) => return Ok(()),
                _ => return Err(Error::InvalidRequest),
            },
            event = live.output.receive() => turn.output(event?, &mut emit),
        }
    }
}

fn decode(data: &str) -> Result<Vec<i16>, Error> {
    let bytes = STANDARD.decode(data).map_err(|_| Error::InvalidRequest)?;
    let (samples, remainder) = bytes.as_chunks::<2>();
    if samples.is_empty() || samples.len() > 3200 || !remainder.is_empty() {
        return Err(Error::InvalidRequest);
    }
    Ok(samples.iter().copied().map(i16::from_le_bytes).collect())
}

#[derive(Default)]
struct Turn {
    streaming: bool,
    muted: bool,
}

impl Turn {
    fn barge_in(&mut self, emit: &mut impl FnMut(Message)) {
        // Buffered playback can outlive turnComplete. Never mute a future turn.
        self.muted = self.streaming;
        emit(Message::AudioBargeIn {});
    }

    fn output(&mut self, event: Event, emit: &mut impl FnMut(Message)) {
        let Event::Content {
            audio,
            interrupted,
            turn_complete,
            ..
        } = event
        else {
            return;
        };
        if interrupted {
            emit(Message::AudioBargeIn {});
        } else if !self.muted {
            for part in audio {
                self.streaming = true;
                for chunk in part.chunks(4800) {
                    emit(Message::AudioChunk {
                        codec: Codec::Pcm,
                        sample_rate_hz: 24000,
                        data_b64: STANDARD.encode(chunk),
                    });
                }
            }
        }
        if interrupted || turn_complete {
            *self = Self::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pcm_and_interruption_boundaries() {
        assert_eq!(decode("AQD//w==").unwrap(), vec![1, -1]);
        assert!(decode("AQ==").is_err());
        let mut turn = Turn::default();
        let mut output = Vec::new();
        let mut emit = |msg| output.push(msg);
        let content = |interrupted, turn_complete| Event::Content {
            audio: vec![vec![1, 2]],
            text: String::new(),
            interrupted,
            turn_complete,
        };
        turn.output(content(false, false), &mut emit);
        turn.barge_in(&mut emit);
        turn.output(content(false, false), &mut emit);
        turn.output(content(true, false), &mut emit);
        turn.output(content(false, true), &mut emit);
        turn.barge_in(&mut emit);
        turn.output(content(false, true), &mut emit);
        use Message::*;
        assert!(matches!(
            output.as_slice(),
            [
                AudioChunk {
                    sample_rate_hz: 24000,
                    ..
                },
                AudioBargeIn {},
                AudioBargeIn {},
                AudioChunk { .. },
                AudioBargeIn {},
                AudioChunk { .. }
            ]
        ));
    }
}
