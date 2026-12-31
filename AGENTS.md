# AGENTS.md — OpenDive Engineering Rules (Codex Cloud)

You are building **OpenDive**, a free, open-source, live interactive desktop and mobile AI assistant (Windows `.exe` + Android `.apk`) inspired by OpenAI Skydive. It combines real-time bidirectional voice, foreground GUI perception/control (Windows UI Automation + live screen grounding), persistent local memory, and a paired Android companion app—powered by a zero-cost BYOK (Bring Your Own Key) runtime stack.

Read `docs/OPENDIVE_BLUEPRINT.md` in full before starting any phase.

---

## 1. Codex Cloud Environment Constraints (CRITICAL)
- **OS & Hardware:** You are running inside a **Codex Cloud Ubuntu 24.04 (`linux/amd64`) VM** with **2 vCPUs, 8 GiB RAM, and an 8 GiB disk limit** (ChatGPT Plus tier).
- **No Local Windows Execution:** You CANNOT execute Win32 APIs, Windows UI Automation, or compile native Windows NSIS `.exe` binaries inside this Linux VM.
  - Gate all Windows-specific Rust code cleanly behind `#[cfg(target_os = "windows")]` and provide cross-platform mock/stub traits for Linux unit testing.
  - **Phase 0 CI Mandate:** Create `.github/workflows/ci.yml` in **Phase 0** using `windows-latest` (for Tauri NSIS `.exe` builds) and `ubuntu-latest` (for Android `.apk` builds) so GitHub Actions compiles and verifies real binaries on every Pull Request.
- **Disk Budget Discipline:** Do NOT install the full Android SDK inside the primary Rust/Node Codex Cloud VM if disk usage approaches 80%. Rely on GitHub Actions `ubuntu-latest` for Android APK compilation unless running inside a dedicated Android Cloud Environment.
- **Secrets & API Keys:** Never commit API keys, `.env` files, or tokens to Git. Local `.env.local` files do not exist in Codex Cloud. Live API tests may only use a Codex Cloud **Network Secret** (`GEMINI_API_KEY`) scoped to `generativelanguage.googleapis.com`, or be mocked when building in `BUILD BYOK FIRST` mode.

---

## 2. Codex Bootstrap Directive (First Turn Only)
When starting a fresh repository or Phase 0:
1. Inspect the repository layout and available Linux container tools (`rustc`, `cargo`, `node`, `pnpm`, `git`). Do NOT check for local Windows toolchains.
2. Summarize your adapted **Phase 0–6** execution plan based on `docs/OPENDIVE_BLUEPRINT.md`.
3. **STOP and ask the user** before opening the Phase 0 PR:
   > "Would you like to configure your free Google AI Studio `GEMINI_API_KEY` as a Codex Cloud Network Secret (restricted to `generativelanguage.googleapis.com`) for live integration tests, or should I proceed with **`BUILD BYOK FIRST`** so you can paste your key directly into the finished app's onboarding screen?"

---

## 3. Repository Architecture
- `crates/opendive-core/` — Cross-platform Rust library: Gemini Live API client, multi-provider router, SQLite + vector memory, WebSocket pairing protocol, safety policy engine, and trait abstractions for OS control & credential vault.
- `apps/desktop/` — Tauri v2 desktop app (React + TypeScript + Tailwind UI for always-on-top live voice HUD, click/action overlay, BYOK onboarding, settings; Rust backend integrating `opendive-core` + `#[cfg(target_os = "windows")]` UIA/DXGI/input modules).
- `apps/android/` — Native Android companion app (Kotlin + Jetpack Compose) for QR pairing, live voice relay, real-time action approval cards, and clipboard/file handoff.
- `.github/workflows/ci.yml` — Automated checks, `windows-latest` `.exe` build, and `ubuntu-latest` `.apk` build.

---

## 4. Coding & Safety Standards
- **Language & Style:**
  - Rust: Edition 2021, strict `clippy` cleanliness, `thiserror` for typed errors, `tokio` async runtime, zero `unwrap()` in production paths.
  - TypeScript: Strict mode (`strict: true`), functional React components, Tailwind CSS.
  - Kotlin: Coroutines + Flow, Jetpack Compose Material 3.
- **Security & Guardrails (Non-Negotiable):**
  - **Tiered Permissions:** Classify every agent action into Tier 0 (Read/Observe), Tier 1 (Reversible UI input), Tier 2 (System/File/App state change), and Tier 3 (Destructive/Financial/Credential/Shell). Tier 2+ requires explicit user confirmation (HUD or Android approval card).
  - **Emergency Kill Switch:** Global hotkey (`Ctrl+Shift+Esc` / configurable) immediately cancels active audio streams, halts pending UI actions, and drops the agent to idle.
  - **Encrypted Storage:** Store user BYOK keys in Windows Credential Manager (DPAPI) on desktop and Android Keystore on mobile—never plaintext JSON.

---

## 5. Verification Commands (Run Before Every PR)
In the Codex Cloud Linux VM, always run:
```bash
# Rust cross-platform core & workspace check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

# Desktop frontend checks
pnpm --dir apps/desktop typecheck
pnpm --dir apps/desktop lint
pnpm --dir apps/desktop build
```
Ensure all GitHub Actions jobs (`windows-latest` build + `ubuntu-latest` Android build) pass after opening the PR.
