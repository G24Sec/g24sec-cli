# g24 — G24SEC from your terminal

## What is G24SEC?

G24SEC is an open cybersecurity competition platform. Organizers host
Capture The Flag (CTF) events — timed hacking competitions — and players
solve security challenges (web exploitation, cryptography, forensics,
reverse engineering, and more) to earn points, climb a global Elo-rated
leaderboard, and collect badges.

If you are new: create a free account on the website, then come back
here. Everything below assumes you have one.

## What is this tool?

`g24` is the official command-line client. Use it two ways:

- **One-shot commands** — `g24 list`, `g24 submit 38 'G24{...}'`
- **Interactive shell** — run bare `g24`, get a `g24>` prompt with the
  same commands, plus command history. `help` lists them, `exit` quits.

## Install

Requires a Rust toolchain, or grab a ready binary from
[Releases](https://github.com/G24Sec/g24sec-cli/releases):

```sh
# from source
cargo install --git https://github.com/G24Sec/g24sec-cli

# or download g24-x86_64-linux from Releases, then:
chmod +x g24-x86_64-linux && sudo mv g24-x86_64-linux /usr/local/bin/g24
```

Check it works: `g24 categories` prints the challenge taxonomy —
no account needed for that one.

## Sign in (browser device flow)

The CLI never sees your password:

```sh
g24 login
# 1. It prints a URL and a XXXX-XXXX code.
# 2. Open the URL (already signed in? one click), check the code matches.
# 3. Approve. The terminal signs itself in.
#
# Token cached at ~/.config/g24/token with 0600 permissions.
# Never approve a code you did not request.
```

```sh
g24 logout   # forget the cached token
g24 me       # your handle, rating, id
```

## Playing

```sh
g24 list --category "Web Exploitation" --limit 20
g24 show 38                       # description, points, artifacts
g24 show "xor vault"              # by name; picker on ambiguity
g24 show                          # no id? pick from a list
g24 get 38 --dest ./ctf/38        # downloads with printed sha256
g24 submit 38 'G24{...}'          # correct answers show +points
g24 hint 38                       # list hints; `--unlock N` pays for one
g24 event cyberlab-the-campus-breach
g24 join cyberlab-the-campus-breach --team "Maseno Knights"
g24 join private-event --code ABC123   # private/unlisted events need an access code
```

Challenges already solved are marked `*` in `list`. Wrong flags can
cost rating points, exactly like the website — same rules, same math.

## Leaderboards

```sh
g24 leaderboard                   # global top 20
g24 leaderboard --event specter-trials-2026
g24 leaderboard --watch           # live refresh (default 15s)
g24 leaderboard --watch --interval 10
```

`--watch` clears and re-renders until Ctrl-C.

## Organising (events and challenges)

Everything the web console does for authoring works from a terminal, from
files you can keep in git. Nothing is created until you run a command
without `--dry-run`, and everything is created hidden/draft.

```sh
g24 orgs                        # organisations you can host under
g24 events                      # events you organise or help run
g24 mine --event spring-ctf     # challenges (incl. hidden) with state
```

### Project layout

```
spring-ctf/
  event.toml                    # the event + the list of challenges
  challenges/
    cold-kitchen/g24.toml       # one challenge manifest per folder
    cold-kitchen/initramfs.cpio.gz
    xor-vault/g24.toml
```

A working copy lives in [`examples/spring-ctf`](examples/spring-ctf) and is
checked by the test suite.

### Challenge manifest (`g24.toml`)

The original keys still work unchanged. New keys are optional.

```toml
title = "Cold Kitchen"            # 3+ characters
category = "Boot to Root"         # see `g24 categories`
difficulty = "hard"               # beginner easy medium hard insane expert
points = 500                      # whole number 10-1000
description = "Markdown text. No minimum length."

# Flags: strings are static and case sensitive. Tables add options.
flags = [
  "G24{plain}",
  { regex = 'G24\{[a-z]+\}', points = 0 },                  # regex flag
  { flag = "g24{any case}", case_sensitive = false, question = "Step 2", message = "Nice" },
]

# Hints: plain strings (free, shown in order) OR tables with a cost. Not both.
hints = [{ title = "Start", content = "Unpack it.", cost = 25 }]

files = ["initramfs.cpio.gz"]     # relative to the manifest, max 10, 200 MB each
external = "https://kitchen.example.com"   # hosted challenge URL
connection_info = "nc kitchen.example.com 31337"

scoring = "dynamic"               # standard | dynamic | manual
initial_points = 500              # dynamic only; event needs dynamic_scoring = true
min_points = 100
decay_limit = 30
decay_function = "exponential"    # exponential | linear | logarithmic

visible = false                   # default: created hidden
release_time = "2027-03-06T09:00:00+03:00"   # RFC 3339
max_attempts = 5                  # 0 = unlimited
unlock_requirements = [12, 13]    # challenge ids that must be solved first
tags = ["linux"]
author = "Charles"
show_author = true
allow_practice = false
unique_flags = false
challenge_type = "web"            # free label, default web
challenge_format = "flag"         # flag quiz attack defend control manual_review
sort_order = 10

event = "spring-ctf"              # event slug (or `event_id = 28`); --event wins
```

### Event manifest (`event.toml`)

```toml
title = "Spring CTF"              # 3+ characters
description = "Two days of hacking."   # 5+ characters
slug = "spring-ctf"               # optional, derived from the title
visibility = "public"             # public | unlisted | private
format = "jeopardy"               # jeopardy attack_defense king_of_hill quiz fire_hose mixed
event_start = "2027-03-06T09:00:00+03:00"   # all dates RFC 3339
event_end = "2027-03-07T21:00:00+03:00"
registration_start = "..."
registration_end = "..."
freeze_at = "..."
max_team_size = 4                 # 1 = solo only
require_approval = false
dynamic_scoring = true
anti_cheat = true
anti_cheat_off = ["automation"]   # modules to switch off
host_organization_id = 7          # from `g24 orgs`
challenges = ["challenges/cold-kitchen", "challenges/xor-vault"]
```

Run `g24 validate <file-or-folder>` to check either kind offline. Errors
mirror the server's rules (title length, points range, difficulty list,
regex safety, dates, event end after start, files present and under 200 MB,
no HTML artifacts). Things the server would silently adjust are reported as
warnings.

### Commands

```sh
g24 validate examples/spring-ctf             # offline, no login
g24 push examples/spring-ctf --dry-run       # print every request, send nothing
g24 push examples/spring-ctf                 # create/update the event and its challenges
g24 push examples/spring-ctf --publish       # ...and make the challenges visible

g24 event-new --manifest event.toml          # create a draft event only
g24 event-update spring-ctf --manifest event.toml
g24 event-set spring-ctf --set maxTeamSize=3 --set requireApproval=true
g24 event-state spring-ctf published         # draft published registration_open live paused ended archived
g24 event-state spring-ctf --add-seconds 900 # extend the clock

g24 new --manifest g24.toml --event spring-ctf          # create hidden
g24 update 38 --manifest g24.toml                       # overwrite fields (flags are replaced)
g24 set 38 --set points=300 --set releaseTime=2027-03-06T09:00:00+03:00
g24 publish 38                               # make visible (a release time still applies)
g24 unpublish 38                             # hide again
g24 publish --manifest g24.toml --live       # create, verify every artifact byte for byte, then show
g24 delete 38 --confirm

g24 files-add 38 ./vuln.zip                  # >3 MB files upload in chunks automatically
g24 files-remove 38 912
g24 uploads list                            # interrupted uploads, with parts already stored
g24 uploads cancel --all                    # discard them so the next attempt starts fresh
g24 verify 38 --manifest g24.toml            # reachability + sha256 against local files
g24 flags 38                                 # list flags (static ones are hashed)
g24 flag-add 38 --flag 'G24{new}' --ignore-case
g24 flag-add 38 --regex 'G24\{[a-z]+\}' --points 50
g24 flag-remove 38 12
g24 hint-add 38 --content "Look at the headers" --cost 20 --title "Headers"
```

Any command that takes a challenge accepts an id or a title, and omitting it
opens a picker over the challenges you manage (event ones included), so you
never need a numeric id from the database. `g24 mine` lists them with their
ids, and the picker shows the same titles. File and flag ids stay numeric:
they are printed by `g24 show`, `g24 verify` and `g24 flags`.

`push` matches challenges to existing ones by title inside the event, so it
is safe to run again: existing challenges are updated (attachments and costed
hints are left alone; use `update --files` / `--replace-hints` on purpose),
new ones are created.

### Results

```sh
g24 submissions spring-ctf --type correct --limit 20
g24 solves 38
g24 leaderboard --event spring-ctf --watch
g24 anticheat spring-ctf
g24 export spring-ctf --table scoreboard --out scoreboard.csv
# tables: scoreboard submissions users teams challenges awards
```

Hints for players: `g24 hint 38` lists costed hints; `g24 hint 38 --unlock 4`
pays for one.

### Notes

- You need the right access: events you own or are staff on, organisation
  managers, or an admin. The server answers 403 otherwise.
- Paid events are Enterprise-only on the server.
- Artifacts above 200 MB are refused; host them elsewhere and link them.
- Large uploads resume. Parts the server already stores are skipped on the
  next run, and the CLI keeps that state in `~/.config/g24/uploads`.
  `g24 uploads cancel --all` discards it, and the server session, so the
  next attempt starts from zero.
- HTML artifacts are rejected by the server (checked locally first).
- `G24_TOKEN` can supply a token for CI instead of `g24 login`; `G24_API`
  or `--api` points the client at another API (a staging server).

## Developing

```sh
cargo build && cargo clippy --all-targets && cargo test
```

Tests never touch the network: manifest and request-building tests are pure,
and the HTTP flow tests run against a throwaway server on 127.0.0.1.

## Troubleshooting

| Symptom | Cause |
|---|---|
| `not signed in` | Run `g24 login` first |
| `session expired` | Token revoked or rotated — `g24 login` again |
| `Server busy` on submit | Platform pool saturated — wait a moment, retry |
| `Rate limit exceeded` | 5 flag tries per minute per challenge |
| publish reports MISMATCH | Re-upload; the remote bytes differ from local |
| `403 ... organiser or event-staff access` | You are not staff on that event/challenge |
| `manifest is not valid` | Run `g24 validate` and fix the listed errors |

## Contributing

Issues and pull requests welcome. Player-facing output strings are the
contract — changing them is a breaking change, say so in the PR.
