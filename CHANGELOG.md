# Changelog

## 0.4.0

Organiser release. Reviewed against the server API contract in
`backend-next` (`app/api/ctf-*`, `lib/challenges.ts`).

### What was out of date
- Challenges were always created hidden and the CLI had no way to show them
  (`PATCH /api/ctf-challenges/:id/visibility`), so `publish` did not publish.
- No event authoring at all (create, settings, state changes, dynamic
  scoring, anti-cheat, schedule).
- Flags could only be plain strings; regex, case-insensitive, per-flag
  points and questions were unsupported (the docs claimed otherwise).
- Hints were only the legacy plain list; costed hints (`/hints`) were not.
- Files went inline in one request; the host refuses bodies above ~4.5 MB.
  Large artifacts now use the chunked upload endpoints.
- Dynamic scoring, release time, attempt limits, unlock chains, tags,
  author, connection info, challenge format/type were not settable from a
  manifest.
- `hint` only called the legacy leveled endpoint; `join` could not give an
  access code for private events.
- Error handling printed raw JSON or panicked on non-JSON responses.

### Added
- `validate` (offline), `push`, `event-new`, `event-update`, `event-set`,
  `event-state`, `update`, `publish <id>`, `unpublish`, `flags`, `flag-add`,
  `flag-remove`, `hint-add`, `orgs`, `events`, `mine`, `submissions`,
  `solves`, `anticheat`, `export`, `--dry-run` on creating commands.
- Event manifest (`event.toml`) and extended challenge manifest; the old
  manifest format is unchanged and still valid.
- `hint --unlock`, `join --code`, `G24_TOKEN` for CI.
- Example project in `examples/spring-ctf`.

### Changed
- Source split into modules (`api`, `manifest`, `requests`, `organiser`,
  `play`, `out`).
- `publish` with no id keeps its old meaning (create and verify) and adds
  `--live`; `publish <id>` makes an existing challenge visible.
- Errors show the server message plus the HTTP status and what to do.
- `submit` now requires both arguments (the picker could never run).
- Removed the unused `files-add --manifest-dir` option.

### Not verified
- Nothing was run against https://g24sec.tech or the live API. HTTP flows
  are tested against a local mock server and the pure request builders.
