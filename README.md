# Monica

Monica is a personal relationship manager: a private place to document your
life and keep track of the people you care about, their important dates,
your notes, calls, tasks and loans, and to be reminded of what matters.

This version is a single-user install of Monica with its backend rewritten in
Rust (`rust/`) and the Vue frontend served as a standalone app:

- The first visit opens a setup page that creates your account; you then
  sign in with a username and password (two-factor authentication
  available). There is no email.
- Reminders are sent to your phone through [Pushover](https://pushover.net).
- Contacts and calendars sync with any CardDAV/CalDAV client.
- Data lives in SQLite (default), MySQL or Postgres, and uploaded files on
  disk.
- An instance administrator (the first user) can create other accounts on
  the admin dashboard; each account has its own users, vaults and settings.

## Features

- Contacts with relationships, addresses, ways to contact them, important
  dates, labels, groups, pets, goals, life events, loans, tasks, calls and
  notes
- Reminders, including automatic birthday reminders
- A journal with posts, slices of life and mood tracking
- Photos and documents
- Several vaults, shared with the users of your account
- Customisable contact page templates, genders, pronouns, relationship types
  and more
- 29 languages

## Run it

With Docker:

```
bun run docker:build
bun run docker:run
```

Then open http://localhost:8080. From source, configuration and the
`monica` commands (such as `monica reset-password <username>`): see
[rust/README.md](rust/README.md).

## Develop

The server is built with Cargo, the frontend with [Bun](https://bun.sh) and
Vite; every task is a `bun run` script (after `bun install`):

- `bun run check` runs every check: ESLint, the script tests, rustfmt, Clippy
  and the server's tests on SQLite. `bun run check:all` also runs the server's
  tests on MySQL and Postgres (see `rust/README.md` for their containers), and
  `bun run test` only the server's tests on SQLite.
- `bun run build` builds the frontend, `bun run build:all` the server too
  (release). Mind the `run`: `bun build` and `bun test` are Bun's own commands.
- `bun run dev` serves the frontend with hot reload against a running server
  (`MONICA_SERVER_URL`, default `http://localhost:8000`).
- `bun run smoke` drives the whole app in a headless browser.
- The API is documented in `resources/js/api/openapi.json`, generated from
  the server (`bun run api:generate` also regenerates the frontend's client).

## Credits and license

Based on [Monica](https://github.com/monicahq/monica) by Regis Freyd, Alexis
Saettler and the Monica contributors. Licensed under the GNU Affero General
Public License v3.0; see [LICENSE.md](LICENSE.md).
