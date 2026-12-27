use std::collections::{BTreeMap, VecDeque};

use super::{Connection, PlayerId, Simulation, ToClient, ToClientOf, ToServer, encode};

/// Ticks between updates to players elsewhere.
const UPDATE_INTERVAL: u32 = 3;
/// Inputs waiting for more ticks than this are squeezed together.
const MAX_WAITING: usize = 8;
/// Messages from one player that are read in each tick. The others wait, so that nobody can keep the
/// server busy by sending without end.
const MAX_MESSAGES: usize = 64;
/// If there were always spare inputs for this many ticks, they only add delay.
const SLACK_WINDOW: u32 = 60;
/// Someone who has sent nothing for this many ticks lets go of all keys.
const SILENCE: u32 = 20;
/// Connections that don't say hello in this many ticks are dropped.
const HELLO_TIMEOUT: u32 = 600;
const MAX_PEERS: usize = 32;

/// Runs the simulation for everyone. Call `tick` at the simulation's tick rate.
pub struct Server<S: Simulation> {
    pub state: S,
    peers: Vec<Peer<S>>,
    next_player: u32,
}

struct Peer<S: Simulation> {
    connection: Box<dyn Connection + Send>,
    trusted: bool,
    /// Ticks between updates.
    interval: u32,
    age: u32,
    /// Set once they have said hello.
    player: Option<PlayerId>,
    refused: bool,
    waiting: VecDeque<(u32, S::Input)>,
    /// The fewest inputs that were waiting lately.
    slack: usize,
    /// The input used last, and its number.
    last: S::Input,
    done: u32,
    silent: u32,
    /// What this client knows.
    sent: Option<S>,
    events: Vec<S::Event>,
}

impl<S: Simulation> Server<S> {
    pub fn new(state: S) -> Self {
        Self { state, peers: Vec::new(), next_player: 0 }
    }

    /// Someone in this program: they may cheat, and get an update every tick.
    pub fn add_local(&mut self, connection: impl Connection + Send + 'static) {
        self.add(Box::new(connection), true, 1);
    }

    /// Someone on another computer.
    pub fn add_remote(&mut self, connection: impl Connection + Send + 'static) {
        if self.peers.len() < MAX_PEERS {
            self.add(Box::new(connection), false, UPDATE_INTERVAL);
        } else {
            log::warn!("the server is full");
        }
    }

    fn add(&mut self, connection: Box<dyn Connection + Send>, trusted: bool, interval: u32) {
        self.peers.push(Peer {
            connection,
            trusted,
            interval,
            age: 0,
            player: None,
            refused: false,
            waiting: VecDeque::new(),
            slack: 0,
            last: S::Input::default(),
            done: 0,
            silent: 0,
            sent: None,
            events: Vec::new(),
        });
    }

    pub fn players(&self) -> usize {
        self.peers.iter().filter(|peer| peer.player.is_some()).count()
    }

    pub fn tick(&mut self) {
        for peer in &mut self.peers {
            peer.receive(&mut self.state, &mut self.next_player);
        }
        let state = &mut self.state;
        self.peers.retain(|peer| {
            let too_slow = peer.player.is_none() && peer.age > HELLO_TIMEOUT;
            let stays = peer.connection.is_open() && !peer.refused && !too_slow;
            if let Some(player) = peer.player.filter(|_| !stays) {
                log::info!("player {} left", player.0);
                state.leave(player);
            }
            stays
        });

        let inputs: BTreeMap<_, _> = self
            .peers
            .iter_mut()
            .filter_map(|peer| peer.player.map(|player| (player, peer.next_input())))
            .collect();
        let events = self.state.step(&inputs);

        for peer in self.peers.iter_mut().filter(|peer| peer.player.is_some()) {
            peer.events.extend(events.iter().cloned());
            if peer.age.is_multiple_of(peer.interval) {
                peer.update(&self.state, &inputs);
            }
        }
        for peer in &mut self.peers {
            peer.age = peer.age.wrapping_add(1);
        }
    }
}

impl<S: Simulation> Peer<S> {
    fn send(&mut self, message: &ToClientOf<S>) {
        self.connection.send(encode(message));
    }

    fn receive(&mut self, state: &mut S, next_player: &mut u32) {
        for _ in 0..MAX_MESSAGES {
            let Some(bytes) = self.connection.receive() else { return };
            if self.refused {
                return;
            }
            match (self.player, postcard::from_bytes(&bytes)) {
                (None, Ok(ToServer::<S::Input>::Hello { protocol })) => {
                    if protocol != S::PROTOCOL {
                        self.refuse("The server runs another version of the game");
                        return;
                    }
                    let player = PlayerId(*next_player);
                    *next_player += 1;
                    log::info!("player {} joined", player.0);
                    state.join(player);
                    self.player = Some(player);
                    self.send(&ToClient::Welcome {
                        player,
                        trusted: self.trusted,
                        state: state.clone(),
                    });
                    self.sent = Some(state.clone());
                }
                (Some(_), Ok(ToServer::Input { number, mut input })) => {
                    if !self.trusted {
                        S::restrict(&mut input);
                    }
                    self.waiting.push_back((number, input));
                    while self.waiting.len() > MAX_WAITING {
                        self.squeeze();
                    }
                }
                _ => {
                    self.refuse("The server did not understand a message");
                    return;
                }
            }
        }
    }

    fn refuse(&mut self, reason: &str) {
        log::warn!("refused a player: {reason}");
        self.send(&ToClient::Refused(reason.into()));
        self.refused = true;
    }

    /// Turns the two oldest inputs into one.
    fn squeeze(&mut self) {
        if let (Some((_, older)), Some((number, newer))) =
            (self.waiting.pop_front(), self.waiting.pop_front())
        {
            self.waiting.push_front((number, S::merge(&older, &newer)));
        }
    }

    fn next_input(&mut self) -> S::Input {
        self.slack = self.slack.min(self.waiting.len());
        if self.age.is_multiple_of(SLACK_WINDOW) {
            if self.slack > 1 {
                self.squeeze();
            }
            self.slack = self.waiting.len();
        }
        if let Some((number, input)) = self.waiting.pop_front() {
            self.done = number;
            self.silent = 0;
            self.last = input;
            return self.last.clone();
        }
        // It is late. Most likely nothing changed.
        self.silent += 1;
        self.last = if self.silent > SILENCE { S::Input::default() } else { S::held(&self.last) };
        self.last.clone()
    }

    fn update(&mut self, state: &S, inputs: &BTreeMap<PlayerId, S::Input>) {
        let Some(sent) = &self.sent else { return };
        let message = ToClient::Update {
            done: self.done,
            patch: state.diff(sent),
            inputs: inputs.iter().map(|(player, input)| (*player, S::held(input))).collect(),
            events: std::mem::take(&mut self.events),
        };
        self.send(&message);
        self.sent = Some(state.clone());
    }
}
