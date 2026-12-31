# OpenDive

OpenDive is a Windows voice assistant with optional Android controls. Bring your own key (BYOK) from Google AI Studio. The PC connects to Gemini Live and keeps your key in Windows Credential Manager. The phone needs no API key.

## Install

Download the Windows `.exe` from [GitHub Releases](https://github.com/presnolid8691-svg/opendive/releases) and run the installer. For the optional companion, open the same release on Android 8.0 or newer, download `OpenDive.apk` and tap it to install. If prompted, allow installs from that source only for this installation. A previous CI debug APK uses a different signature and must be uninstalled first.

## Connect Gemini (BYOK)

1. Sign in to [Google AI Studio](https://aistudio.google.com/apikey). Choose **Create API key**, select or create a Google Cloud project and copy the key. Check the project's [pricing](https://ai.google.dev/gemini-api/docs/pricing) and quota before use. Free access depends on the model and region. A ChatGPT subscription does not cover Gemini usage.
2. Launch OpenDive on Windows. In **Connect Gemini**, paste the key into **Gemini API key** and select **Verify and save key**. The Ollama checkbox only saves a future fallback preference. No environment file is needed.
3. OpenDive checks Google's model list before saving the key. Clear your clipboard after pasting. Never share the key in screenshots, issues or clipboard sync.
4. Click the floating orb, choose **Talk**, allow microphone access and ask a short question. The PC streams audio to Google. Speak during playback to interrupt, or choose **Mute** to end the session.

**Troubleshooting**

- **Key rejected** — Copy the complete key again. Check that it is active and its restrictions allow the Gemini API.
- **Cannot reach Google** — Check internet access to `generativelanguage.googleapis.com` and retry. If saving fails, check Windows Credential Manager under your Windows account.
- **Key saved but voice fails** — Check microphone permissions, project quota and access to `gemini-3.1-flash-live-preview`. The model list check alone cannot verify Live access.

**Replace or revoke a key.** Choose **Stop** to disconnect the phone and stop audio, expand the orb and choose **Replace Gemini key**. Verify and save the new key, then delete the old key in AI Studio. If a key leaks, revoke it immediately in AI Studio.

## Windows foreground controls

1. Put an app such as Notepad immediately behind the HUD and choose **Scan foreground window**. The HUD hides while OpenDive takes an MSS-style GDI snapshot and reads up to 100 visible UI Automation controls. Screenshots and marks stay local. Other windows overlapping the capture area may appear in the image.
2. Select a number or use the target list. Scroll uses signed wheel ticks. Drag requires a different destination. Typing clicks a field first and checks focus before sending Unicode input. Use **Preview action** only when ready to act. Ordinary scrolling proceeds automatically after a brief highlight.
3. Review Tier 2 and 3 requests on the HUD. Denial, expiry after 30 seconds, or a changed target prevents dispatch. The separate overlay is click-through. **Ctrl+Shift+Esc** cancels the session globally and may also open Windows Task Manager. Scan again to start a new session.

This build uses manual action selection. There is no automatic forwarding of screenshots or keys. Elevated windows, protected surfaces, and apps without accessible controls may block capture or input.

## Pair the Android companion

1. Put both devices on a trusted private IPv4 LAN. Allow OpenDive through the Windows firewall on private networks only.
2. Expand the desktop orb, select the PC's LAN address and choose **Pair phone**. Anyone with this QR can authorize actions during the session. Keep it private. On Android choose **Scan QR code** and allow camera access. If multicast discovery fails, the app uses the QR address. You can also enter a private IPv4 address before scanning.
3. The code contains a single-use token and an ephemeral TLS certificate. It expires after two minutes. Only the service name and network endpoint are advertised by mDNS. Android verifies the TLS hostname and public key before sending the token. Leaving the app stops the microphone and disconnects. Scan a fresh code to reconnect.
4. Choose **Talk** on either device and grant microphone access. One microphone streams at a time.
5. Try a harmless action from the desktop. Tier 2 and 3 cards share one 30-second decision across devices. Only the first valid response counts. The PC checks the target before acting. Voice chat has no automatic input privileges. **Stop all**, desktop **Stop**, or **Ctrl+Shift+Esc** cancels voice, revokes pairing and stops pending work.
6. Send plain text explicitly with **Send clipboard** on either device. Inspect the received text and choose **Copy** to replace the destination clipboard. The limit is 16 KiB in UTF-8. There is no background clipboard reader.

For a device smoke test, also try an expired code, deny a request, interrupt a long response from each microphone and stop during a pending action. Automated tests use loopback WSS and mocked Gemini frames without a live API key.

## Publish a release (maintainers)

Before the first tag, create a dedicated Android signing key outside the repository with JDK 17. Keep a secure backup of the keystore and password for future updates.

```sh
keytool -genkeypair -storetype PKCS12 -keystore opendive.p12 -alias opendive -keyalg RSA -keysize 3072 -validity 10000
```

In **Settings → Secrets and variables → Actions**, set repository secrets `ANDROID_KEYSTORE_BASE64` (the base64-encoded contents of `opendive.p12`) and `ANDROID_KEYSTORE_PASSWORD` (the store and key password). Never commit either value. No Gemini key is required.

Update the desktop and Android versions, increment Android's `versionCode`, then push a version tag such as `v0.1.0` on the reviewed commit. After CI passes, the release workflow signs and verifies the APK and publishes it alongside the Windows NSIS installer.
