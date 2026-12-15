use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::windows::named_pipe,
};

use crate::*;

use self::client::EOF;

pub struct MockServer {
    pipe: BufReader<named_pipe::NamedPipeServer>,
    connected: bool,
    state: Vec<Monitor>,
    checks: Vec<Box<dyn FnOnce(ServerCommand) + Send>>,
}

impl MockServer {
    pub fn new(name: &str) -> Self {
        let server = named_pipe::ServerOptions::new()
            .access_inbound(true)
            .access_outbound(true)
            .reject_remote_clients(true)
            .create(format!(r"\\.\pipe\{}", name))
            .unwrap();

        Self {
            pipe: BufReader::new(server),
            connected: false,
            state: Vec::new(),
            checks: Vec::new(),
        }
    }

    pub fn state(&self) -> &[Monitor] {
        &self.state
    }

    pub fn check_next(&mut self, cb: impl FnOnce(ServerCommand) + Send + 'static) {
        self.checks.push(Box::new(cb));
    }

    pub async fn pump(&mut self) {
        if !self.connected {
            self.pipe
                .get_ref()
                .connect()
                .await
                .expect("Failed to connect");
            self.connected = true;
        }

        // Keep any bytes read past this frame for the next pump.
        let mut frame = Vec::new();
        self.pipe.read_until(EOF, &mut frame).await.unwrap();
        assert_eq!(frame.pop(), Some(EOF), "Pipe closed before end of command");
        let cmd: ServerCommand = serde_json::from_slice(&frame).expect("Invalid command");
        for check in self.checks.drain(..) {
            check(cmd.clone());
        }

        let server = self.pipe.get_mut();
        let changed = match cmd {
            ServerCommand::Request(RequestCommand::SnugUpdate {
                monitors,
                replacing,
            }) => {
                let outcome = match crate::merge_snug_update(&self.state, monitors, replacing) {
                    Ok(monitors) => {
                        self.state = monitors;
                        crate::SnugUpdateResult::Applied
                    }
                    Err(outcome) => outcome,
                };
                let mut reply = serde_json::to_vec(&ReplyCommand::SnugUpdate(outcome)).unwrap();
                reply.push(EOF);
                server
                    .write_all(&reply)
                    .await
                    .expect("Failed to write reply");
                outcome == crate::SnugUpdateResult::Applied
            }
            ServerCommand::Request(RequestCommand::State) => {
                let reply = ReplyCommand::State(self.state.clone());
                let mut reply = serde_json::to_vec(&reply).unwrap();
                reply.push(EOF);

                server
                    .write_all(&reply)
                    .await
                    .expect("Failed to write reply");
                false
            }
            // This legacy transport mock intentionally lacks the owned protocol.
            // Its production state machine is exercised by the driver harness.
            ServerCommand::Request(_) => false,
            ServerCommand::Driver(DriverCommand::Notify(monitors)) => {
                self.state = monitors;
                true
            }
            ServerCommand::Driver(DriverCommand::Remove(ids)) => {
                self.state.retain(|m| !ids.contains(&m.id));
                true
            }
            ServerCommand::Driver(DriverCommand::RemoveAll) => {
                self.state.clear();
                true
            }
        };

        if changed {
            let event = EventCommand::Changed(self.state.clone());
            let mut event = serde_json::to_vec(&event).unwrap();
            event.push(EOF);

            server
                .write_all(&event)
                .await
                .expect("Failed to write event");
        }
    }
}

#[tokio::test]
async fn pump_handles_one_frame_at_a_time_and_finishes_each_reply() {
    const NAME: &str = "virtualdisplaydriver-mock-pipelined-state";
    let mut server = MockServer::new(NAME);
    let client = named_pipe::ClientOptions::new()
        .open(format!(r"\\.\pipe\{NAME}"))
        .unwrap();
    let mut client = BufReader::new(client);
    let mut request = serde_json::to_vec(&RequestCommand::State).unwrap();
    request.push(EOF);
    client
        .get_mut()
        .write_all(&request.repeat(2))
        .await
        .unwrap();

    let mut expected = serde_json::to_vec(&ReplyCommand::State(Vec::new())).unwrap();
    expected.push(EOF);
    for _ in 0..2 {
        server.pump().await;
        let mut reply = Vec::new();
        client.read_until(EOF, &mut reply).await.unwrap();
        assert_eq!(reply, expected);
    }
}
