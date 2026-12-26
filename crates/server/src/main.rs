//! Runs the game for others, without a window. Players can do anything that the rules allow, but
//! nobody can cheat.

use engine::net::{Listener, Server, Socket};
use sim::World;

const HELP: &str = "\
Usage: spaceship-server [--listen ADDRESS] [--seed NUMBER]
       spaceship-server --check ADDRESS

  --listen ADDRESS  where players can join, 127.0.0.1:7777 by default, which only this computer can
                    reach. 0.0.0.0:7777 is reachable from every network it is on.
                    There is no password or encryption: anyone who can reach it can play.
                    unix:/some/file listens at a file instead, for a proxy on the same computer.
  --seed NUMBER     which world to make
  --check ADDRESS   only see if a server answers there, without joining";

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    if let Err(error) = run() {
        eprintln!("error: {error}\nTry --help.");
        std::process::exit(2);
    }
}

fn run() -> Result<(), String> {
    let mut address = "127.0.0.1:7777".to_string();
    let mut seed = 2002;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(());
            }
            "--check" => return Socket::connect(&value()?).map(drop),
            "--listen" => address = value()?,
            "--seed" => seed = value()?.parse().map_err(|_| "--seed must be a whole number")?,
            _ => return Err(format!("unknown option {arg}")),
        }
    }
    let listener =
        Listener::new(&address).map_err(|e| format!("could not listen at {address}: {e}"))?;
    log::info!("players can join at {}", listener.address());
    Server::new(World::demo(seed)).run(listener)
}
