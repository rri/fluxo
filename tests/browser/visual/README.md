# Visual record

Screenshots of every page and state listed in `docs/ui.md` §2, to check that a change to markup or
styles moves only what it means to. Not part of CI: screenshots depend on the machine's fonts.

```sh
cargo build -p fluxo && cp target/debug/fluxo /tmp/fluxo-before   # the build to compare against
cd tests/browser/visual
./visual.sh seed /tmp/fluxo-before            # once: a seeded instance (≈1 min)
./visual.sh shoot /tmp/fluxo-before before    # ≈10 min for all ~400 shots
# … change things, cargo build …
./visual.sh shoot ../../../target/debug/fluxo after
./visual.sh diff before after                 # changed share per shot, largest first
./visual.sh side before after ada-goal-launch__desk-light.png 0 1800
```

- `seed.mjs` sets up the instance as **ada** (Administrator), signs up **kofi**, **lin** (with 2FA)
  and **bob**, and builds teams (a hierarchy, a pending move, shares, links),
  goals in every state (forecast, nebulous, no steps, achieved, every step done, archived, long
  text), tasks (started, done, unattached), risks, an invitation and a transfer waiting for kofi.
- `capture.mjs` screenshots each scenario for each variant: desktop (1280), phone (390) and narrow
  (320); light and dark; with and without JavaScript. Interactions (an open menu, a hovered step,
  the live policy preview, an issued recovery code) are scenarios too.
- `compare.mjs` counts changed pixels per screenshot and writes red-on-grey diff images. A change of
  height moves everything below it, so check large numbers side by side (`side`).

## The README's screenshots

```sh
cargo build -p fluxo && cd tests/browser/visual
./visual.sh readme ../../../target/debug/fluxo   # ≈1 min → docs/screenshots
```

`readme.mjs` seeds a fresh instance with a small, realistic plan (an organization with two teams, a
launch goal with a goal beneath it, needs, risks, a finished and a started step, and a Personal
goal), reads the Updates that seeding made, then shoots the goal page, Focus and Goals in light,
the team page in dark (1280 wide, at 2×), and a goal on a phone in dark (390 wide, at 3×). Run it
again after a visible change so the README stays true.
