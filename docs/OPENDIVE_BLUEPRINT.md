# OpenDive — Master Engineering Blueprint (Codex Cloud Edition)

**Project:** OpenDive (Free, Open-Source Windows `.exe` + Android `.apk` Live Interactive AI Assistant)  
**Target Workflow:** OpenAI Codex Cloud (Ubuntu 24.04 VM + GitHub Actions CI/CD)  
**Recommended Codex Model:** `GPT-6.3 Astra` (`Medium` reasoning for standard phases; `High` for Phase 1 architecture & Phase 3 Win32/vision grounding)

---

## 1. Vision & Core Capabilities
OpenDive replicates the live, foreground-interactive experience of OpenAI Skydive at **zero ongoing cost** for both personal use and public BYOK (Bring Your Own Key) distribution:

1. **Live Bidirectional Voice (Barge-In Ready):** Sub-second voice-to-voice interaction with Voice Activity Detection (VAD) and instant interruption when the user speaks.
2. **Foreground Visual + Accessibility Control:** Operates real desktop apps interactively (not hidden background scripts) by fusing **Windows UI Automation (UIA)** accessibility trees with **DXGI/MSS live screen capture** and visual element grounding.
3. **Agentic Brain & Local Memory:** Multi-step planning, tool calling, visual action feedback overlays (highlighting where it is about to click), and persistent local memory stored in SQLite.
4. **Paired Android Companion App:** Pair PC and phone via QR code over local Wi-Fi (mDNS + encrypted WebSocket) or remotely (Tailscale / Cloudflare Tunnel) for live voice commands, real-time action approval cards, and clipboard/file handoff.
5. **Public-Ready BYOK Distribution:** Ships as a clean Windows `.exe` installer and Android `.apk`. First-launch onboarding guides users to paste their own free Google AI Studio API key (stored encrypted locally).

---

## 2. Zero-Cost Runtime AI Stack (BYOK)

Because ChatGPT Plus covers *development* in Codex Cloud but does not include free runtime API calls inside deployed apps, OpenDive uses a **free-tier-first, multi-provider BYOK stack**:

| Layer | Primary Free Provider (Default) | Fallback / Offline Option |
| :--- | :--- | :--- |
| **Live Voice & Audio** | **Google AI Studio — Gemini Live API** (WebSocket bidirectional audio, free tier) | Local pipeline: Silero VAD + Faster-Whisper/Moonshine STT + Piper/Edge TTS |
| **Screen Perception & Grounding** | **Gemini Multimodal Vision** + Windows UIA Accessibility Tree fusion | Compact local VLM via Ollama / Set-of-Mark bounding-box overlay |
| **Agentic Reasoning & Tools** | **Gemini Flash** (Google AI Studio free tier) | Automatic failover to Groq, Cerebras, OpenRouter free models, or local Ollama |
| **Memory & Embeddings** | Local **SQLite + `sqlite-vec`** (100% free, offline, private) | Full-text search (FTS5) fallback |

### Public BYOK Onboarding Flow
1. On first launch, the desktop app checks the OS credential vault (`keyring` / Windows DPAPI).
2. If no key is found, it displays a clean **Setup Wizard** explaining how to get a free `GEMINI_API_KEY` from Google AI Studio (`aistudio.google.com/apikey`), with an optional toggle for fallback providers (Groq/OpenRouter/Ollama).
3. The app validates the key with a lightweight test request, encrypts it into the OS vault, and transitions to the floating Live HUD.

---

## 3. Monorepo Structure

```text
opendive/
├── AGENTS.md
├── docs/
│   └── OPENDIVE_BLUEPRINT.md
├── Cargo.toml                  # Rust workspace root
├── package.json                # pnpm workspace root
├── .github/
│   └── workflows/
│       └── ci.yml              # Phase 0: Linux tests + Windows .exe + Android .apk
├── crates/
│   └── opendive-core/
│       ├── src/
│       │   ├── lib.rs
│       │   ├── protocol.rs     # Shared JSON/WebSocket schemas (PC <-> Android)
│       │   ├── gemini.rs       # Gemini Live WebSocket + REST tool-calling client
│       │   ├── router.rs       # Rate-limit aware provider fallback router
│       │   ├── memory.rs       # SQLite + FTS5/vector memory store
│       │   ├── safety.rs       # Tier 0-3 permission & kill-switch engine
│       │   └── os_traits.rs    # Platform-agnostic traits for UIA, Screen, Input, Vault
└── apps/
    ├── desktop/                # Tauri v2 (React + TS + Tailwind + Rust backend)
    │   ├── src/                # HUD, Action Overlay, Onboarding Wizard, Settings
    │   └── src-tauri/
    │       └── src/
    │           ├── main.rs
    │           ├── win_uia.rs      # #[cfg(target_os = "windows")] UI Automation
    │           ├── win_capture.rs  # #[cfg(target_os = "windows")] DXGI/MSS capture
    │           ├── win_input.rs    # #[cfg(target_os = "windows")] Mouse/Keyboard synth
    │           └── pairing.rs      # Local WebSocket server + QR token + mDNS
    └── android/                # Kotlin + Jetpack Compose companion app
        └── app/src/main/java/com/opendive/companion/
            ├── MainActivity.kt
            ├── network/        # Encrypted WebSocket client + mDNS discovery
            ├── audio/          # Live mic streaming & barge-in playback
            └── ui/             # QR Scanner, Voice Orb, Approval Cards, Clipboard
```

---

## 4. Key Technical Contracts

### 4.1. PC ↔ Android WebSocket Protocol (`crates/opendive-core/src/protocol.rs`)
All messages use a versioned JSON envelope over TLS/WSS (or authenticated WS on LAN with ephemeral pairing token):

```json
{
  "v": 1,
  "id": "uuid-v4",
  "ts": 1735641600000,
  "type": "ACTION_APPROVAL_REQUEST",
  "payload": {
    "action_id": "act_9182",
    "tier": 2,
    "summary": "Click 'Send' in Gmail to email project_report.pdf",
    "screenshot_b64": "<optional-cropped-preview>",
    "timeout_ms": 30000
  }
}
```

**Core Message Types:**
- `PAIR_HANDSHAKE` / `PAIR_ACK` (QR token + device name + public key)
- `AUDIO_CHUNK` / `AUDIO_BARGE_IN` (PCM/Opus frames for live voice relay)
- `AGENT_STATE` (`IDLE`, `LISTENING`, `THINKING`, `ACTING`, `WAITING_APPROVAL`)
- `ACTION_APPROVAL_REQUEST` / `ACTION_APPROVAL_RESPONSE` (`APPROVE`, `DENY`, `KILL_ALL`)
- `CLIPBOARD_SYNC` (bidirectional text handoff)

### 4.2. Safety & Action Tiering (`crates/opendive-core/src/safety.rs`)
- **Tier 0 (Auto):** Capture screen, read UIA tree, query local memory.
- **Tier 1 (Auto + Visual Overlay):** Focus window, scroll, move cursor, type in non-sensitive fields. Always flashes a brief target highlight on the transparent overlay before clicking.
- **Tier 2 (Confirm):** File modification, sending messages/emails, form submission, installing software. Pauses and prompts on Desktop HUD + paired Android app.
- **Tier 3 (Hard Block / Explicit Confirm):** Terminal/PowerShell execution, deleting files, password/payment fields.
- **Global Kill Switch:** `Ctrl+Shift+Esc` immediately broadcasts `KILL_ALL`, aborts Tokio tasks, and releases all synthetic input keys.

---

## 5. Codex Cloud Adaptation & CI/CD Strategy

To work smoothly within ChatGPT Plus Codex Cloud limits (**Ubuntu 24.04, 8 GiB disk**):
1. **GitHub Actions in Phase 0:** `.github/workflows/ci.yml` runs three parallel jobs on every push/PR:
   - `core-linux`: `cargo test --workspace` + `cargo clippy` + `pnpm typecheck && pnpm lint`
   - `desktop-windows` (`windows-latest`): Builds the real Tauri v2 Windows `.exe` (NSIS installer) and uploads it as a downloadable GitHub Artifact.
   - `android-apk` (`ubuntu-latest`): Builds the debug/release Android `.apk` using Gradle and uploads it as a downloadable GitHub Artifact.
2. **Cross-Platform Compilation:** All Win32 crates (`windows`, `uiautomation`, etc.) must live under `[target.'cfg(windows)'.dependencies]` in `Cargo.toml` so Linux `cargo test` compiles fast without Windows headers.
3. **API Key Handling:** Never hardcode keys. In `BUILD BYOK FIRST` mode, write deterministic mock tests for `gemini.rs`. If the user provides a Codex Cloud Network Secret (`GEMINI_API_KEY`), gate live smoke tests behind `#[ignore]` or an env-var check.

---

## 6. Phased Build Plan & Acceptance Criteria

### Phase 0: Monorepo Scaffold & CI/CD Pipeline
- **Goal:** Initialize Cargo workspace, pnpm workspace, Tauri v2 skeleton, Android Gradle skeleton, and `.github/workflows/ci.yml`.
- **Acceptance:** `cargo test --workspace` passes on Linux; GitHub Actions produces a downloadable skeleton `.exe` (`windows-latest`) and `.apk` (`ubuntu-latest`).

### Phase 1: Core Brain, Protocol, Memory & Safety (`opendive-core`)
- **Goal:** Implement `gemini.rs` (Gemini Live WebSocket + tool calling), `router.rs` (fallback logic), `memory.rs` (SQLite), `safety.rs` (Tier 0–3 + kill switch), and `protocol.rs`.
- **Acceptance:** 100% of unit tests pass in Codex Cloud Linux VM with mocked Gemini responses and in-memory SQLite.

### Phase 2: Desktop Live HUD, BYOK Onboarding & Encrypted Vault (`apps/desktop`)
- **Goal:** Build the floating always-on-top Tauri v2 Voice Orb HUD, transparent click-through Action Overlay window, BYOK Setup Wizard, and OS Keychain vault integration.
- **Acceptance:** `pnpm typecheck && pnpm lint && pnpm build` pass; Windows CI builds the `.exe` cleanly.

### Phase 3: Windows Foreground Control Engine (`#[cfg(target_os = "windows")]`)
- **Goal:** Implement Windows UIA tree walker, DXGI/MSS screen capture, Set-of-Mark coordinate grounding, synthetic mouse/keyboard execution, and global `Ctrl+Shift+Esc` kill switch.
- **Acceptance:** Linux mock trait tests pass; `windows-latest` CI compiles all Win32 modules with zero warnings.

### Phase 4: Local Pairing Server & Live Audio Pipeline
- **Goal:** Add local WebSocket pairing server, QR code generator in Desktop Settings, mDNS broadcast, and desktop microphone/speaker streaming with barge-in support.
- **Acceptance:** Integration test verifies QR token handshake, encrypted message round-trip, and `ACTION_APPROVAL_REQUEST` flow.

### Phase 5: Android Companion App (`apps/android`)
- **Goal:** Build Kotlin + Jetpack Compose app with CameraX QR scanner, mDNS/manual IP connection, live voice orb, real-time Tier 2/3 approval cards, and clipboard sync.
- **Acceptance:** GitHub Actions `ubuntu-latest` compiles a clean, installable `.apk` artifact.

### Phase 6: Public Release Packaging & Documentation
- **Goal:** Add GitHub Release workflow (tagged builds attach `.exe` + `.apk`), user-friendly `README.md` with BYOK setup guide, and final end-to-end polish.
- **Acceptance:** Tagged release automatically publishes downloadable Windows `.exe` and Android `.apk` ready for public users.
