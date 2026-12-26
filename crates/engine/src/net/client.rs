use std::collections::{BTreeMap, VecDeque};

use super::{Connection, PlayerId, Simulation, ToClient, ToClientOf, ToServer, encode};

/// Stops predicting when the server hasn't answered for this many ticks.
const MAX_PREDICTED: usize = 90;

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Waiting for the server to let us in.
    Joining,
    Playing,
    /// Over, for this reason.
    Lost(String),
}

/// One player's side of the game.
pub struct Client<S: Simulation> {
    connection: Box<dyn Connection>,
    status: Status,
    game: Option<Playing<S>>,
}

struct Playing<S: Simulation> {
    me: PlayerId,
    trusted: bool,
    /// The last state the server sent.
    confirmed: S,
    /// What we think it is by now, and one tick earlier.
    now: S,
    before: S,
    /// Our inputs that were not in the confirmed state yet.
    pending: VecDeque<(u32, S::Input)>,
    sent: u32,
    /// What the others were last doing.
    inputs: BTreeMap<PlayerId, S::Input>,
}

impl<S: Simulation> Client<S> {
    pub fn new(connection: impl Connection + 'static) -> Self {
        let mut connection: Box<dyn Connection> = Box::new(connection);
        connection.send(encode(&ToServer::<S::Input>::Hello { protocol: S::PROTOCOL }));
        Self { connection, status: Status::Joining, game: None }
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    /// The state to show, once the server let us in.
    pub fn now(&self) -> Option<&S> {
        self.game.as_ref().map(|game| &game.now)
    }

    /// The state one tick before `now`, for drawing moments in between.
    pub fn before(&self) -> Option<&S> {
        self.game.as_ref().map(|game| &game.before)
    }

    pub fn me(&self) -> Option<PlayerId> {
        self.game.as_ref().map(|game| game.me)
    }

    /// May we do everything? Otherwise the server ignores cheats.
    pub fn is_trusted(&self) -> bool {
        self.game.as_ref().is_some_and(|game| game.trusted)
    }

    /// How many ticks ahead of the server's last word we are.
    pub fn ticks_ahead(&self) -> usize {
        self.game.as_ref().map_or(0, |game| game.pending.len())
    }

    /// Sends the input for the next tick and predicts what it does. Returns what we caused by it.
    pub fn send(&mut self, mut input: S::Input) -> Vec<S::Event> {
        let Some(game) = self.game.as_mut().filter(|_| self.status == Status::Playing) else {
            return Vec::new();
        };
        if game.pending.len() >= MAX_PREDICTED {
            return Vec::new();
        }
        if !game.trusted {
            S::restrict(&mut input);
        }
        game.sent += 1;
        let message = ToServer::Input { number: game.sent, input: input.clone() };
        self.connection.send(encode(&message));
        game.pending.push_back((game.sent, input.clone()));
        let events = game.predict(input);
        events.into_iter().filter(|e| game.now.caused_by(e) == Some(game.me)).collect()
    }

    /// Takes in everything the server sent. Returns what others caused.
    pub fn receive(&mut self) -> Vec<S::Event> {
        let mut happened = Vec::new();
        let mut updated = false;
        while let Some(bytes) = self.connection.receive() {
            match (postcard::from_bytes::<ToClientOf<S>>(&bytes), &mut self.game) {
                (Ok(ToClient::Welcome { player, trusted, state }), None) => {
                    self.status = Status::Playing;
                    self.game = Some(Playing {
                        me: player,
                        trusted,
                        now: state.clone(),
                        before: state.clone(),
                        confirmed: state,
                        pending: VecDeque::new(),
                        sent: 0,
                        inputs: BTreeMap::new(),
                    });
                }
                (Ok(ToClient::Update { done, patch, inputs, events }), Some(game)) => {
                    game.confirmed.apply(patch);
                    game.pending.retain(|(number, _)| *number > done);
                    game.inputs = inputs.into_iter().collect();
                    let me = Some(game.me);
                    happened
                        .extend(events.into_iter().filter(|e| game.confirmed.caused_by(e) != me));
                    updated = true;
                }
                (Ok(ToClient::Refused(reason)), _) => {
                    self.status = Status::Lost(reason);
                    return happened;
                }
                _ => {
                    self.status = Status::Lost("The server sent something strange".into());
                    return happened;
                }
            }
        }
        if let Some(game) = self.game.as_mut().filter(|_| updated) {
            game.reconcile();
        }
        if !self.connection.is_open() && !matches!(self.status, Status::Lost(_)) {
            self.status = Status::Lost("Lost the connection to the server".into());
        }
        happened
    }
}

impl<S: Simulation> Playing<S> {
    fn predict(&mut self, input: S::Input) -> Vec<S::Event> {
        self.before = self.now.clone();
        self.inputs.insert(self.me, input);
        self.now.step(&self.inputs)
    }

    /// Goes back to what the server said and does everything after that again.
    fn reconcile(&mut self) {
        self.now = self.confirmed.clone();
        for (_, input) in self.pending.clone() {
            self.predict(input);
        }
    }
}
