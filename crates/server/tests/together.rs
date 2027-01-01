//! Plays over real sockets on this computer.

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use engine::net::{Client, Connection, Listener, Server, Socket, Status, memory_pair};
use glam::{Vec2, vec2};
use sim::{Biome, DT, Entity, Event, Place, PlayerInput, World};

/// Starts a server that ends with the test program, and returns its address.
fn serve() -> String {
    serve_at("127.0.0.1:0")
}

fn serve_at(address: &str) -> String {
    let listener = Listener::new(address).unwrap();
    let address = listener.address().to_string();
    thread::spawn(move || Server::new(World::demo(7)).run(listener));
    address
}

fn join(address: &str) -> Client<World> {
    let mut client = Client::new(Socket::connect(address).unwrap());
    let start = Instant::now();
    while *client.status() == Status::Joining && start.elapsed() < Duration::from_secs(5) {
        client.receive();
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(*client.status(), Status::Playing);
    client
}

/// Everyone plays in real time.
fn play(clients: &mut [(&mut Client<World>, PlayerInput)], seconds: f32) {
    let mut next = Instant::now();
    for _ in 0..(seconds / DT) as u32 {
        for (client, input) in clients.iter_mut() {
            client.receive();
            client.send(input.clone());
        }
        next += Duration::from_secs_f32(DT);
        thread::sleep(next.saturating_duration_since(Instant::now()));
    }
}

fn entity(client: &Client<World>) -> Entity {
    client.now().unwrap().player(client.me().unwrap()).unwrap()
}

#[test]
fn two_players_on_one_ship_see_each_other_move() {
    let address = serve();
    let (mut a, mut b) = (join(&address), join(&address));
    let still = PlayerInput::default();
    play(&mut [(&mut a, still.clone()), (&mut b, still.clone())], 0.3);
    let (me_a, me_b) = (entity(&a), entity(&b));
    assert_ne!(me_a, me_b);

    let place = |client: &Client<World>, who| client.now().unwrap().entities.places[who];
    let start = place(&b, me_a);
    assert_eq!(start.on, place(&b, me_b).on, "both are on the same ship");
    let walking = PlayerInput { movement: vec2(-1.0, 0.0), aim: 1.0, ..still.clone() };
    play(&mut [(&mut a, walking), (&mut b, still.clone())], 0.5);
    let walked = place(&a, me_a).pos.distance(start.pos);
    assert!((1.0..2.5).contains(&walked), "{walked}");
    play(&mut [(&mut a, still.clone()), (&mut b, still.clone())], 0.5);
    let apart = place(&b, me_a).pos.distance(place(&a, me_a).pos);
    assert!(apart < 0.01, "both agree on where: {apart}");

    // Items, too.
    let gun = PlayerInput { slot: Some(1), ..still.clone() };
    a.send(gun);
    play(&mut [(&mut a, still.clone()), (&mut b, still.clone())], 0.3);
    assert_eq!(b.now().unwrap().entities.crews[me_a].selected, 1);

    drop(a);
    play(&mut [(&mut b, still)], 0.3);
    assert!(!b.now().unwrap().entities.places.has(me_a), "they left");
}

#[test]
fn everyone_sees_a_leg_come_off() {
    let address = serve();
    let (mut a, mut b) = (join(&address), join(&address));
    let still = PlayerInput::default();
    // The second one starts to port of the first.
    // The rifle, which keeps shooting.
    let ready = PlayerInput { slot: Some(2), ..still.clone() };
    a.send(ready);
    let aim = PlayerInput { aim: std::f32::consts::PI, slope: -0.45, ..still.clone() };
    play(&mut [(&mut a, aim.clone()), (&mut b, still.clone())], 0.3);
    play(&mut [(&mut a, PlayerInput { fire: true, ..aim.clone() }), (&mut b, still.clone())], 0.6);
    play(&mut [(&mut a, aim.clone()), (&mut b, still)], 0.8);
    let victim = entity(&b);
    let (a, b) = (&a.now().unwrap().entities, &b.now().unwrap().entities);
    assert_eq!(a.parts[victim], b.parts[victim]);
    assert!(a.parts[victim].0.contains(&None), "{:?}", a.parts[victim]);
    assert!(!a.pieces.is_empty());
    assert_eq!(a.pieces, b.pieces);
}

#[test]
fn strangers_cannot_cheat() {
    let address = serve();
    let mut client = join(&address);
    let cheat = PlayerInput {
        movement: vec2(0.0, 1.0),
        noclip: true,
        biome: Some(Biome::Space),
        ..Default::default()
    };
    play(&mut [(&mut client, cheat)], 1.5);
    let world = client.now().unwrap();
    assert_eq!(world.biome, Biome::Towers);
    let place = world.entities.places[entity(&client)];
    assert!(world.entities.structures[place.on].layout.hull.contains(place.pos));
}

#[test]
fn garbage_gets_you_thrown_out_without_hurting_others() {
    let address = serve();
    let mut fine = join(&address);
    let mut rude = Socket::connect(&address).unwrap();
    rude.send(vec![0xff; 300]);
    let mut huge = Socket::connect(&address).unwrap();
    huge.send(vec![0; 1 << 20]);
    play(&mut [(&mut fine, PlayerInput::default())], 0.5);
    for socket in [&mut rude, &mut huge] {
        while socket.receive().is_some() {}
        assert!(!socket.is_open());
    }
    assert_eq!(*fine.status(), Status::Playing);
}

#[test]
fn someone_who_goes_silent_stops_walking() {
    let address = serve();
    let (mut a, mut b) = (join(&address), join(&address));
    let walking = PlayerInput { movement: vec2(-0.3, 0.0), ..Default::default() };
    let still = PlayerInput::default();
    play(&mut [(&mut a, walking), (&mut b, still.clone())], 0.2);
    // Still connected, but silent.
    play(&mut [(&mut b, still.clone())], 0.8);
    let who = entity(&a);
    let before = b.now().unwrap().entities.places[who];
    play(&mut [(&mut b, still)], 0.3);
    assert_eq!(b.now().unwrap().entities.places[who], before);
}

#[test]
fn prediction_is_exact_when_nobody_interferes() {
    let mut server = Server::new(World::demo(7));
    let (ours, theirs) = memory_pair();
    server.add_local(theirs);
    let mut client = Client::<World>::new(ours);
    server.tick();
    client.receive();
    for tick in 0..300 {
        let movement = vec2((tick as f32 * 0.1).sin(), -0.6);
        client.send(PlayerInput { movement, ..Default::default() });
        server.tick();
        let predicted = client.now().unwrap().clone();
        client.receive();
        assert!(predicted == *client.now().unwrap(), "mispredicted tick {tick}");
        assert!(predicted == server.state);
    }
}

#[test]
fn climbing_is_predicted_too() {
    let mut world = World::demo(7);
    let ship = world.entities.ships.entities().next().unwrap();
    for door in world.entities.doors.values_mut() {
        (door.opening, door.open) = (true, 1.0);
    }
    world.spawn = Place { on: ship, deck: 1, pos: vec2(6.9, 3.6) };
    let platform = world.surfaces().next().unwrap();
    world.remove(platform);
    let mut server = Server::new(world);
    let (ours, theirs) = memory_pair();
    server.add_local(theirs);
    let mut client = Client::<World>::new(ours);
    server.tick();
    client.receive();
    let (mut climbed, mut dangled, mut walked) = (0, 0, 0);
    for tick in 0..1800 {
        let input = match tick {
            0..18 => PlayerInput { movement: vec2(1.0, 0.0), ..Default::default() },
            18..100 => {
                PlayerInput { movement: vec2(0.0, -1.0), crouch: true, ..Default::default() }
            }
            100..400 => PlayerInput { climb: vec2(-0.6, 0.3), ..Default::default() },
            400..405 => PlayerInput { jump: true, ..Default::default() },
            405..500 => PlayerInput { crouch: tick > 415, ..Default::default() },
            // Then the same with a rope.
            500 => PlayerInput { tie: true, ..Default::default() },
            501..700 => PlayerInput { climb: vec2(-0.9, -0.1), ..Default::default() },
            700..702 => PlayerInput { jump: true, ..Default::default() },
            702..850 => PlayerInput::default(),
            850..1500 => PlayerInput { climb: vec2(0.3, 1.0), ..Default::default() },
            // Around on the roof.
            _ => PlayerInput {
                movement: Vec2::from_angle(tick as f32 * 0.02),
                jump: tick % 50 == 0,
                ..Default::default()
            },
        };
        client.send(input);
        server.tick();
        let predicted = client.now().unwrap().clone();
        client.receive();
        assert!(predicted == *client.now().unwrap(), "mispredicted tick {tick}");
        assert!(predicted == server.state);
        let me = predicted.player(client.me().unwrap()).unwrap();
        dangled += u32::from(predicted.is_dangling(me));
        climbed += u32::from(predicted.is_climbing(me));
        walked += u32::from(predicted.is_on_roof(me) && predicted.in_control(me));
    }
    assert!(climbed > 700 && dangled > 140 && walked > 250, "{climbed} {dangled} {walked}");
}

#[cfg(unix)]
#[test]
fn works_without_a_network_through_a_file() {
    let file = std::env::temp_dir().join(format!("spaceship-test-{}", std::process::id()));
    let address = format!("unix:{}", file.display());
    // The second one takes over a file that was left behind.
    drop(Listener::new(&address).unwrap());
    let mut client = join(&serve_at(&address));
    play(&mut [(&mut client, PlayerInput::default())], 0.2);
    assert_eq!(*client.status(), Status::Playing);
    std::fs::remove_file(&file).unwrap();

    std::fs::write(&file, "not a socket").unwrap();
    assert!(Listener::new(&address).is_err(), "other files are left alone");
    std::fs::remove_file(&file).unwrap();
}

#[test]
fn everyone_is_told_once_about_every_shot() {
    let address = serve();
    let (mut a, mut b) = (join(&address), join(&address));
    let still = PlayerInput::default();
    let aim = PlayerInput { aim: std::f32::consts::FRAC_PI_2, ..still.clone() };
    a.send(PlayerInput { slot: Some(2), ..aim.clone() });
    play(&mut [(&mut a, aim.clone()), (&mut b, still.clone())], 0.3);
    let (mut own, mut others) = (Vec::new(), Vec::new());
    let mut next = Instant::now();
    for tick in 0..90 {
        own.extend(a.receive());
        others.extend(b.receive());
        own.extend(a.send(PlayerInput { fire: tick < 30, ..aim.clone() }));
        others.extend(b.send(still.clone()));
        next += Duration::from_secs_f32(DT);
        thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    let count = |events: &[Event]| {
        let shots = events.iter().filter(|event| matches!(event, Event::Shot { .. })).count();
        let hits = events.iter().filter(|event| matches!(event, Event::Hit { .. })).count();
        (shots, hits)
    };
    assert_eq!(count(&own), count(&others));
    assert_eq!(count(&own).0, count(&own).1);
    assert!((4..=6).contains(&count(&own).0), "{:?}", count(&own));
    assert!(a.now().unwrap().entities.bullets.is_empty());
    assert!(b.now().unwrap().entities.bullets.is_empty());
}

/// Repeats its last message without end.
struct Flood {
    messages: Vec<Vec<u8>>,
    read: Arc<AtomicUsize>,
}

impl Connection for Flood {
    fn send(&mut self, _: Vec<u8>) {}

    fn receive(&mut self) -> Option<Vec<u8>> {
        let read = self.read.fetch_add(1, Ordering::Relaxed);
        assert!(read < 100_000, "the server never stops reading");
        self.messages.get(read).or(self.messages.last()).cloned()
    }

    fn is_open(&self) -> bool {
        true
    }
}

#[test]
fn nobody_can_keep_the_server_busy_by_sending_without_end() {
    // What a real client says first.
    let mut server = Server::new(World::demo(7));
    let (ours, theirs) = memory_pair();
    let (to_server, mut messages) = memory_pair();
    server.add_local(theirs);
    let mut client = Client::<World>::new(Tap { inner: ours, copy: to_server });
    server.tick();
    client.receive();
    client.send(PlayerInput::default());
    let messages: Vec<_> = std::iter::from_fn(|| messages.receive()).collect();
    assert_eq!(messages.len(), 2);

    let read = Arc::new(AtomicUsize::new(0));
    server.add_remote(Flood { messages, read: read.clone() });
    for _ in 0..10 {
        server.tick();
    }
    assert_eq!(server.players(), 2);
    assert!(read.load(Ordering::Relaxed) < 1000);
}

/// Also sends everything somewhere else.
struct Tap<C: Connection> {
    inner: C,
    copy: C,
}

impl<C: Connection> Connection for Tap<C> {
    fn send(&mut self, message: Vec<u8>) {
        self.copy.send(message.clone());
        self.inner.send(message);
    }

    fn receive(&mut self) -> Option<Vec<u8>> {
        self.inner.receive()
    }

    fn is_open(&self) -> bool {
        self.inner.is_open()
    }
}
