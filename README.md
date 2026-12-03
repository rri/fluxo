<p align="center">
  <a href="https://fluxo.dev"><img src="docs/readme-banner.svg" width="540" alt="fluxo: critical-path planning"></a>
</p>

<p align="center"><a href="https://fluxo.dev">fluxo.dev</a></p>

Critical-path planning: accelerate goals by focusing on the work that decides when they finish,
and on removing the risk and ambiguity along it.

- **Goals** break down into goals and tasks. Every goal feeds a bigger one, here or not.
- **Forecasts** come from a Monte Carlo simulation of estimates, clarity, coverage and risks:
  P50/P85 dates, each step's criticality, and the most likely critical path.
- **Focus** ranks what to do next by how much expected delay it removes.
- **An API** lets scripts, agents and apps do what a person can, with a personal access token or
  "Sign in with fluxo" (OAuth): [`docs/api.md`](docs/api.md).
- **Teams** keep their work to themselves: every goal lives in one team, or in your Personal
  space, and is visible nowhere else unless a team shares it, read-only, with another team in
  its organization. Each team's managers decide where it sits in its organization.

<p align="center">
  <img src="docs/screenshots/goal.png" width="880" alt="A goal page: the goal, its forecast (P50 and P85 finish, spread, risk exposure, and the distribution of 10,000 runs), and the path of steps leading to it, with the most likely critical path drawn in blue and each step's criticality">
  <br><sub>A goal: when it will likely finish, and which steps decide that.</sub>
</p>

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/focus.png" alt="Focus: the next things to do, ranked by how much expected delay each removes, with De-risk and Do items"></td>
    <td width="50%"><img src="docs/screenshots/goals.png" alt="Goals: every goal, each with its finish dates, coverage and the step that's critical now"></td>
  </tr>
  <tr>
    <td><sub><b>Focus</b> ranks what to do next by the days it saves.</sub></td>
    <td><sub><b>Goals</b>: each with its finish, coverage and what's critical now.</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/team.png" alt="A team page in dark mode: its members and managers"></td>
    <td align="center"><img src="docs/screenshots/phone.png" width="240" alt="A goal and its forecast on a phone, in dark mode"></td>
  </tr>
  <tr>
    <td><sub><b>Teams</b> keep their work to themselves.</sub></td>
    <td align="center"><sub>Light or dark, on any screen.</sub></td>
  </tr>
</table>

Read more:

- How each page and state should behave, with the rule IDs the tests cite: [`docs/spec.md`](docs/spec.md)
  (and which tests cover each rule: [`docs/spec-coverage.md`](docs/spec-coverage.md))
- Every page and its states, and how the markup and styles are layered: [`docs/ui.md`](docs/ui.md)
- How forecasts and Focus gains are calculated: [`docs/forecasting.md`](docs/forecasting.md)
- Decisions made while building it: [`docs/implementation-plan.md`](docs/implementation-plan.md)
- What it defends against, and the risks it accepts: [`docs/threat-model.md`](docs/threat-model.md)
- How teams, sharing and isolation work: [`docs/teams.md`](docs/teams.md)
- The API for scripts, agents and apps, with every endpoint: [`docs/api.md`](docs/api.md)

## Layout

| Path | What |
|---|---|
| [`crates/fluxo-sim`](crates/fluxo-sim) | The simulation engine (pure, no I/O) |
| [`crates/fluxo-core`](crates/fluxo-core) | Domain rules: access, organizations of teams and their policies, usernames, working calendars |
| [`crates/fluxo-web`](crates/fluxo-web) | Web app: routes, pages (askama), sign-in, forecasts, Focus |
| [`crates/fluxo`](crates/fluxo) | The server binary |
| [`migrations/`](migrations) | SQLite schema |
| [`tests/browser/`](tests/browser) | Playwright tests, with and without JavaScript |
| [`tests/security/`](tests/security) | Security suite: a black-box penetration test of a throwaway instance |
| [`scripts/`](scripts) | Refresh the sqlx query metadata; seed a demo goal; draw the home-screen icons |
| [`deploy/`](deploy) | Server files and how deploys work |

## Development

Requires Rust 1.88 or later. CI pins Rust 1.98.1 (in [`ci.yml`](.github/workflows/ci.yml)), so new
lints can't fail a deploy unannounced; 1.88 is the declared minimum and isn't tested. The browser
tests also need Node.

```sh
cargo run -p fluxo            # http://127.0.0.1:8080, data in ./data
```

CI runs these, and any failure blocks the deploy:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings   # warnings fail
cargo test --workspace --locked
cargo audit --deny warnings --ignore RUSTSEC-2026-0459 --ignore RUSTSEC-2023-0071 --ignore RUSTSEC-2026-0374
```

`cargo audit` comes from `cargo install cargo-audit`. Why each advisory is waived is in
[`ci.yml`](.github/workflows/ci.yml) and [`docs/threat-model.md`](docs/threat-model.md).

On first start, fluxo logs a one-time link to create the Administrator account:

```text
Create the Administrator account: http://127.0.0.1:8080/setup?token=…
```

A new link is printed on every start until setup is done. Set `FLUXO_SETUP_TOKEN` to keep it the same.

- **Browser tests** run Chromium (with and without JavaScript) and Firefox against a built binary:

  ```sh
  cargo build -p fluxo
  cd tests/browser && npm ci && npx playwright install chromium firefox
  npm test                                    # against target/debug/fluxo
  FLUXO_BIN=../../target/release/fluxo npm test   # or another build
  ```

  If the browsers fail to start for want of system libraries, install those with
  `npx playwright install --with-deps chromium firefox` (Debian and Ubuntu only). CI skips this
  step: it runs the tests in Playwright's own container image, against the production binary from
  the build job.

- **Security suite**: a black-box penetration test (about 150 checks) against a throwaway instance;
  needs python3 with `requests`, takes about two minutes, and exits 1 if any check fails:

  ```sh
  ./tests/security/run.sh
  ```

- **Changing SQL?** Run [`scripts/sqlx-prepare.sh`](scripts/sqlx-prepare.sh) to refresh the query
  metadata in `.sqlx/`, so builds work without a database.
- **Sample data:** [`scripts/seed-demo.sh`](scripts/seed-demo.sh) sets up a brand-new server and
  enters a demo goal through its own forms.
- **Testing from another machine over plain HTTP?** Set `FLUXO_SECURE_COOKIES=false`.

Test and dev builds optimise dependencies, because password hashing is about 25 times slower without
optimisation. Release builds use full link-time optimisation; see [`Cargo.toml`](Cargo.toml).

## Running in production

The build needs the musl target and a musl C compiler, because SQLite is compiled in.
Install them once:

```sh
rustup target add x86_64-unknown-linux-musl
sudo apt install musl-tools        # Debian/Ubuntu, as CI does; elsewhere, the package with musl-gcc
```

Then build it:

```sh
FLUXO_COMMIT=$(git rev-parse HEAD) cargo build --release --locked -p fluxo --target x86_64-unknown-linux-musl
```

The result, `target/x86_64-unknown-linux-musl/release/fluxo`, is one static binary that needs
nothing else on the server. `FLUXO_COMMIT` is optional: `fluxo --version` prints the commit
it names, or "local build" without it.

fluxo speaks plain HTTP on localhost. Put a reverse proxy with HTTPS in front of it.
How https://fluxo.dev is set up (Caddy and systemd), and deployed by
[CI](.github/workflows/ci.yml) on every push to `main`, is in [`deploy/README.md`](deploy/README.md).

```text
fluxo [serve]        run the server (the default)
fluxo backup PATH    copy the database to PATH (a consistent snapshot; safe while running)
fluxo --version      print the version and the commit it was built from
```

### Configuration

Settings come from a TOML file: `$FLUXO_CONFIG` if set, else `/etc/fluxo/fluxo.toml` if it exists,
else the built-in defaults for local use. Environment variables override individual settings.
See [`deploy/fluxo.toml`](deploy/fluxo.toml) for the file fluxo.dev uses.

| Setting | Environment | Default |
|---|---|---|
| `listen` | `FLUXO_LISTEN` | `127.0.0.1:8080` |
| `public_url` | `FLUXO_PUBLIC_URL` | none (links use the Host) |
| `data_dir` | `FLUXO_DATA_DIR` | `./data` |
| `key_file` | `FLUXO_KEY_FILE` | `<data_dir>/secret.key` |
| `secure_cookies` | `FLUXO_SECURE_COOKIES` | `true` |
| `trusted_proxies` | `FLUXO_TRUSTED_PROXIES` | `["127.0.0.1", "::1"]` |
| `backup_keep` | `FLUXO_BACKUP_KEEP` | `7` nightly snapshots |
| `setup_token` | `FLUXO_SETUP_TOKEN` | random each start |

Logging is set with `RUST_LOG` (for example `RUST_LOG=debug`).

### Data and backups

`data_dir` holds:

- `fluxo.db`: the SQLite database
- `secret.key`: encrypts 2FA secrets. It is created on first start unless `key_file` names one.
- `backups/`: nightly snapshots, keeping the newest `backup_keep`

Back up the key separately from the database. Without it, 2FA secrets can't be read.

## License

AGPL-3.0-only. See [`LICENSE`](LICENSE).
