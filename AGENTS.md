# OpenMouse Workspace Rules

## Core Architecture Invariants
- **`unsafe_code = "forbid"`** is enforced across the entire `openmouse-v2` Cargo workspace. Never introduce `unsafe` blocks.
- **Single HID ownership:** Only `openmoused` (holding OS `flock` on `daemon.lock` and `hid-owner.lock`) may open real HID devices. `openmouse-ui` and `omctl` are pure IPC clients (except explicit `OPENMOUSE_MOCK` UI test mode).
- **Hardware pacing safety (`1d57:fa60`):** Never send two *accepted* `SET_FEATURE` writes to CompX wireless receivers closer than `>= 1000 ms` apart (`PacingPolicy::compx_wireless()`). Fast `80 ms` retry is permitted *only* once per query on instant (`< 50 ms`) USB EP0 `EPIPE` STALLs.
- **Ground-truth silicon reference:** Read `openmouse-v2/docs/hardware-quirks.md` before changing HID descriptor parsing, CompX report lengths, `0xA0` handshakes, or sleep/wake behavior.
- **UI scope discipline:** When working on core/protocol/daemon tasks, avoid modifying UI layout or styling unless requested; keep `headless_ui.rs` element keys intact.

## Verification Gates
- Run `just check` (or `cargo clippy --workspace --all-targets -- -D warnings`) and `just test` (`cargo test --workspace -- --test-threads=1`) before declaring any Rust change complete.
- Always test negative/boundary IPC & CLI states (asleep, offline/`connected: false`, disconnected, rejected writes) — not only happy-path `connected: true`.
- For hardware changes, run the relevant `--ignored` live hardware gate(s) (`just gate-live`, or `OPENMOUSE_REQUIRE_AWAKE=1` when verifying live writes).
- After updating binaries locally, install via `openmouse-v2/packaging/linux/install-linux.sh` and verify `systemctl --user is-active openmoused && omctl status`.

## Worker Delegation Discipline (Neon + OpenCode Server)
- **Strictly NO Antigravity subagents:** Never call `invoke_subagent`, `define_subagent`, or `swarm`. Keep Neon as the sole Antigravity agent and delegate parallelizable work (10–30+ workers) via the `opencode-workers` skill using the running OpenCode background server (`opencode api session.create` / `session.prompt` / `session.active` / `session.diff` / `session.switchModel` and `opencode run`) on `opencode-go/deepseek-v4.1-flash`, switching to `opencode-go/glm-5.3-flash` whenever DeepSeek fails logically or programmatically.
- Delegate bounded, self-contained tasks (`<= 350` lines, 1–3 files, docs/scripts/unit tests/read-only research) with explicit `ALLOWED FILES` scope fences.
- Keep large stateful orchestrators (`openmouse-core/src/engine.rs`, `openmouse-daemon/src/main.rs`) directly on Neon.
- Follow topological crate waves: never launch a compiling worker for a downstream crate while an upstream crate is mid-edit (use disjoint file waves or `--worktree` isolation).
- Audit every worker diff line-by-line (especially locks, atomics, timeouts, and multi-line RPC framing) before accepting.
