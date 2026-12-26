# Hosting a server on a Mac with OrbStack and Tailscale

Only people you invite can reach the server, and nothing has to be opened on the router.

- The game runs in a container without any network. It can only be reached through a file it shares with the
  Tailscale container, so a hole in the game would not lead to the Mac or the rest of the home network.
- The Tailscale container passes connections on, with encryption. It needs the internet, and has no
  special rights.
- The Mac fetches the newest image itself every five minutes. GitHub never gets access to the Mac.

What is left to trust: Tailscale, OrbStack, and everyone who can push to `main`, as the Mac runs whatever is there
(inside that container). Keep two-factor authentication on for GitHub.

## Setting it up

1. On GitHub, make the package `spaceship-server` public, after the first time that it was published:
   profile > Packages > spaceship-server > Package settings > Change visibility.
2. In the Tailscale admin console:
   - turn on MagicDNS and HTTPS certificates (DNS page). The name of the server then appears in public lists of
     certificates, but that does not make it reachable;
   - add the tag and rules below (Access controls page). If the policy still allows everything
     (`"src": ["*"], "dst": ["*"], "ip": ["*"]`), remove that rule, or the server could start connections to
     your other devices, and friends you share it with would not be limited to the game. Check first what else relies on it;
   - make an auth key with the tag `tag:spaceship`, not reusable (Settings > Keys).
3. Copy this folder to the Mac, and start it once with the key:
   `TS_AUTHKEY=tskey-auth-... docker compose up -d`. It isn't needed again after that.
4. Run `./install-updates.sh` for the updates, and let OrbStack start at login.
5. Share the machine `spaceship` with friends (Machines > ... > Share). They need a free Tailscale account.

```json
"tagOwners": { "tag:spaceship": ["autogroup:admin"] },
"grants": [
  { "src": ["autogroup:member", "autogroup:shared"], "dst": ["tag:spaceship"], "ip": ["tcp:80", "tcp:443"] },
  { "src": ["autogroup:member"], "dst": ["autogroup:self"], "ip": ["*"] }
]
```

The first rule is the game. The second lets each person reach only their own devices.

## Playing

- Browser: `https://andreighita2002.github.io/spaceship-game/?server=wss://spaceship.YOUR-TAILNET.ts.net`
- Program: `spaceship --connect spaceship.YOUR-TAILNET.ts.net:80`. Tailscale encrypts this too.
