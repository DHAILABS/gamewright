# The Shattered Kingdom

An original Gamewright demonstration. The market is burning. Follow the compass north to Vera in the guildhall. Learn the rain charm at the fountain and cast near the stalls. Fire spreads along two rows. Saving a stall early protects those down the line. If the market falls, clear the ash and continue. Ride beyond the walls to ring the four bells, rescue the caravans and restore two wards.

Run `play` or `play.exe` from the extracted preview in a writable directory. In the source SDK use `cargo run --locked --bin shattered-kingdom` from `games/kingdom`. Pass game options after `--`. High uses additional lighting, water reflections and temporal filtering. Use `--quality low` for smaller GPUs.

## Controls

- Move with WASD, turn with Left and Right, hold Shift to run. The courier swims, climbs and rides according to the terrain and quest.
- E talks, trades, mounts and dismounts. Press 1 to cast rain or break a seal. Press 2 to ring a bell or raise a ward.
- I opens the satchel. L toggles English and Norwegian objectives, scripted dialogue and interface labels.
- In solo play press F2 to name the keeper. Enter confirms and Escape cancels. F5 writes `valley-save.json` in the current directory. F9 resumes. R restarts without deleting the file. Escape exits outside text entry.
- With SDL2 and a detected controller, the sticks move and turn. A interacts, B runs, X and Y cast, and Back opens the satchel. On touch screens drag on the left and tap on the right for interaction and spells.

## Private parties

Each participant sets the same fresh random `GW_KINGDOM_KEY` of at least 32 bytes. For a loopback session run `./play --serve 127.0.0.1:38751`. Set `GW_KINGDOM_SERVER=127.0.0.1:38751` on each client. Choose a distinct positive integer `GW_KINGDOM_PLAYER` per player to resume a session within two minutes. Pair two casts of 2 within five seconds and twelve metres for ten seconds of shared speed. Quest progress and damage remain per player. Nearby players appear within 32 metres, up to sixteen at once.

Use trusted peers only. The shared key protects packets in transit. Anyone with it can impersonate another player. There are no accounts, matchmaking or public hosting services. Server state lasts for the process lifetime.

## Authoring

In solo play point `GW_KINGDOM_RULES` at a directory containing both `guild.json` and `siege.json` from the SDK. The game reloads valid edits and reports failures on stderr. Keep edits with your save. Inventory checks use those rules on resume.

```sh
./play --check
./play --inspect buy '{"coins":9}' 2
./play --network-check
./play --quality low --benchmark --fps 60 --frames 601
```

The check runs the complete guided route without a GPU. The inspector prints instructions, register changes and the next operation at the breakpoint. The party check starts an isolated local server. Its simulated clients use loopback only.
