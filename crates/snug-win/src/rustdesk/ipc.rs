use super::{HostIdentity, RemoteViewport, SessionIdentity, SessionSample};
use serde::Deserialize;
use std::io::{self, Read, Write};

const REQUEST: &[u8] = br#"{"t":"SnugViewport","c":null}"#;
const MAX_REPLY: usize = 128;

pub(super) fn request(
    pipe: &mut (impl Read + Write),
    host: HostIdentity,
) -> io::Result<SessionSample> {
    send(pipe, REQUEST)?;
    response(pipe, host)
}

pub(super) fn connections(pipe: &mut (impl Read + Write)) -> io::Result<u32> {
    send(pipe, br#"{"t":"VideoConnCount","c":null}"#)?;
    #[derive(Deserialize)]
    #[serde(tag = "t", content = "c", deny_unknown_fields)]
    enum CountReply {
        VideoConnCount(u32),
    }
    let CountReply::VideoConnCount(count) = serde_json::from_slice(&read_payload(pipe)?)?;
    if count > 1024 {
        return Err(invalid("invalid RustDesk connection count"));
    }
    Ok(count)
}

fn send(pipe: &mut impl Write, request: &[u8]) -> io::Result<()> {
    let mut message = Vec::with_capacity(request.len() + 1);
    message.push((request.len() << 2) as u8);
    message.extend_from_slice(request);
    pipe.write_all(&message)?;
    Ok(())
}

fn read_payload(reader: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut head = [0; 4];
    reader.read_exact(&mut head[..1])?;
    let size_bytes = usize::from(head[0] & 3) + 1;
    reader.read_exact(&mut head[1..size_bytes])?;
    let len = (u32::from_le_bytes(head) >> 2) as usize;
    if !(1..=MAX_REPLY).contains(&len) {
        return Err(invalid("invalid RustDesk IPC frame length"));
    }
    let mut payload = [0; MAX_REPLY];
    reader.read_exact(&mut payload[..len])?;
    Ok(payload[..len].to_vec())
}

fn response(reader: &mut impl Read, host: HostIdentity) -> io::Result<SessionSample> {
    let reply = serde_json::from_slice::<Reply>(&read_payload(reader)?)?;
    match reply {
        Reply::SnugViewport(None) => Ok(SessionSample::Idle),
        Reply::SnugViewport(Some(viewport)) if viewport.display_mode().is_some() => {
            Ok(SessionSample::Active {
                session_id: SessionIdentity {
                    host,
                    controller: Some(viewport.session),
                },
                viewport: Some(viewport),
            })
        }
        Reply::SnugViewport(Some(_)) => Err(invalid("invalid RustDesk session or viewport")),
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[derive(Deserialize)]
#[serde(tag = "t", content = "c", deny_unknown_fields)]
enum Reply {
    SnugViewport(Option<RemoteViewport>),
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: HostIdentity = HostIdentity {
        pid: 42,
        created: 123,
    };

    #[derive(Default)]
    struct Duplex {
        sent: Vec<u8>,
        received: std::io::Cursor<Vec<u8>>,
    }

    impl Read for Duplex {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            self.received.read(out)
        }
    }

    impl Write for Duplex {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.sent.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn frame(body: &[u8]) -> Vec<u8> {
        let key = usize::from(body.len() > 63);
        let mut data = ((body.len() << 2) | key).to_le_bytes()[..=key].to_vec();
        data.extend_from_slice(body);
        data
    }

    #[test]
    fn accepts_the_versioned_idle_and_active_replies() {
        let idle = frame(REQUEST);
        assert_eq!(
            response(&mut idle.as_slice(), HOST).unwrap(),
            SessionSample::Idle
        );
        let active =
            frame(br#"{"t":"SnugViewport","c":{"session":74,"width":1080,"height":2160}}"#);
        assert_eq!(
            response(&mut active.as_slice(), HOST).unwrap(),
            SessionSample::Active {
                session_id: SessionIdentity {
                    host: HOST,
                    controller: Some(74)
                },
                viewport: Some(RemoteViewport {
                    session: 74,
                    width: 1080,
                    height: 2160
                })
            }
        );
    }

    #[test]
    fn the_authenticated_host_is_part_of_the_controller_identity() {
        let body = br#"{"t":"SnugViewport","c":{"session":74,"width":1080,"height":2160}}"#;
        let sample = |host| response(&mut frame(body).as_slice(), host).unwrap();
        let first = sample(HOST);
        let restarted = sample(HostIdentity {
            created: HOST.created + 1,
            ..HOST
        });
        assert_ne!(
            first, restarted,
            "controller IDs can be reused after host restart"
        );
        let SessionSample::Active {
            viewport: first_canvas,
            ..
        } = first
        else {
            panic!()
        };
        let SessionSample::Active {
            viewport: next_canvas,
            ..
        } = restarted
        else {
            panic!()
        };
        assert_eq!(
            first_canvas, next_canvas,
            "the raw controller canvas is preserved"
        );
    }

    #[test]
    fn rejects_unbounded_truncated_ambiguous_and_incompatible_frames() {
        assert_eq!(
            response(&mut [0xff; 4].as_slice(), HOST)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            response(&mut [16, b'{'].as_slice(), HOST)
                .unwrap_err()
                .kind(),
            io::ErrorKind::UnexpectedEof
        );
        for body in [
            r#"{"t":"VideoConnCount","c":1}"#,
            r#"{"t":"SnugViewport","c":null,"extra":1}"#,
            r#"{"t":"SnugViewport","c":{"session":0,"width":1080,"height":2160}}"#,
            r#"{"t":"SnugViewport","c":{"session":74,"width":0,"height":2160}}"#,
            r#"{"t":"SnugViewport","c":{"session":74,"width":1080,"height":2160,"extra":1}}"#,
            r#"{"t":"SnugViewport","c":{"session":74,"width":1080,"width":1440,"height":2160}}"#,
        ] {
            assert!(
                response(&mut frame(body.as_bytes()).as_slice(), HOST).is_err(),
                "{body}"
            );
        }
    }

    #[test]
    fn sends_only_the_read_only_viewport_request() {
        let mut duplex = Duplex {
            received: std::io::Cursor::new(frame(REQUEST)),
            ..Default::default()
        };
        assert_eq!(request(&mut duplex, HOST).unwrap(), SessionSample::Idle);
        assert_eq!(duplex.sent, frame(REQUEST));
    }

    #[test]
    fn connections_accepts_only_bounded_count_replies_and_sends_the_count_request() {
        let request = br#"{"t":"VideoConnCount","c":null}"#;
        for (body, expected) in [
            (br#"{"t":"VideoConnCount","c":0}"#.as_slice(), 0),
            (br#"{"t":"VideoConnCount","c":1}"#.as_slice(), 1),
            (br#"{"t":"VideoConnCount","c":1024}"#.as_slice(), 1024),
        ] {
            let mut duplex = Duplex {
                received: std::io::Cursor::new(frame(body)),
                ..Default::default()
            };
            assert_eq!(connections(&mut duplex).unwrap(), expected);
            assert_eq!(duplex.sent, frame(request));
        }

        for body in [
            br#"{"t":"VideoConnCount","c":-1}"#.as_slice(),
            br#"{"t":"VideoConnCount","c":1025}"#.as_slice(),
            br#"{"t":"VideoConnCount","c":1,"extra":true}"#.as_slice(),
            br#"{"t":"SnugViewport","c":null}"#.as_slice(),
        ] {
            let mut duplex = Duplex {
                received: std::io::Cursor::new(frame(body)),
                ..Default::default()
            };
            assert!(connections(&mut duplex).is_err());
            assert_eq!(duplex.sent, frame(request));
        }
    }
}
