# Setup page assets

Three files, no framework, no build step, no external resource: the board
is on an isolated network and these are served from the firmware image
(ADR 0001 component 8).

- `index.html` - every page of the setup UI as one document: Status,
  Network, MQTT, Switch, Nodes, Rules, Security, Firmware, Maintenance,
  plus the first-setup and login panels.
- `app.js` - the whole client: `/id` on load decides between first setup,
  login and the application; everything else is `fetch` against
  `/api/v1/...`.
- `style.css` - layout and colours.

## dist/ is committed on purpose

`./build.sh` gzips the three files into `dist/*.gz` with `gzip -9 -n`
(no timestamp, so the output is reproducible) and
`granite-fw/src/http.rs` embeds those with `include_bytes!`, serving them
with `Content-Encoding: gzip`.

The gzipped files are committed rather than generated during the cargo
build: `include_bytes!` has to find them when the ESP-IDF build runs, and
the firmware build must not depend on `gzip` being installed or on a
build-script ordering. **Re-run `./build.sh` after editing any asset**,
and commit `dist/` with the change. `./build.sh --check` fails when
`dist/` is stale, which is what CI should call.

The script also enforces the 100 KB uncompressed budget from ADR 0001
("the HTTP assets (gzip'd, under 100 KB)"). Current size: 97607 bytes
raw, 27607 gzipped (`index.html` 31333 -> 8586, `app.js` 61582 ->
17434, `style.css` 4692 -> 1587), so there is about 4.7 KB of raw
budget left: the next page that needs a form of its own probably costs
more than that. `--check` still writes the fresh
`dist/`; what it adds is a non-zero exit when what was committed did
not match.

## Running it against the simulator

```
cd firmware
cargo run -p granite-sim -- serve --port 8443 --assets web
```

`granite-sim` serves these same files, so the page can be developed
without a board. `--assets <dir>` serves them from disk, so an edit
needs no `build.sh` and no rebuild; without it the simulator serves the
uncompressed copies of these three files that were compiled into it
(`granite-sim/src/assets.rs` embeds `web/*`, not `web/dist/*.gz`: only
the firmware serves the gzipped ones). The path is relative to the
working directory, so it is `web` from `firmware/` and `../web` from
`firmware/granite-sim/`. Add `--no-tls` to drop the self-signed
certificate warning while working over `http://127.0.0.1:8443`. See
`granite-sim/README.md` for the first-setup curl sequence.
