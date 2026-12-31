# opendive
OpenDive — Free real-time audio-visual Desktop (.exe) and Android (.apk) AI assistant powered by Google Gemini API (BYOK)

## Windows desktop · Phases 2 and 3

1. Install the NSIS build from the Windows CI artifact. Create a key in [Google AI Studio](https://aistudio.google.com/apikey) and paste it in the setup window. The app checks the models endpoint before writing to Windows Credential Manager. No key is needed for tests.
2. Click the floating orb to expand it. Put an app such as Notepad immediately behind the HUD and choose **Scan foreground window**. The HUD hides while OpenDive takes an MSS-style GDI snapshot and reads up to 100 visible UI Automation controls. Screenshots and marks stay local. Other windows overlapping the capture area may appear in the image.
3. Select a number or use the target list. Scroll uses signed wheel ticks. Drag requires a different destination. Typing clicks a field first and checks focus before sending Unicode input. Use **Preview action** only when ready to act. Ordinary scrolling proceeds automatically after a brief highlight.
4. Review Tier 2 and 3 requests on the HUD. Denial, expiry after 30 seconds, or a changed target prevents dispatch. The separate overlay is click-through. **Ctrl+Shift+Esc** cancels the session globally and may also open Windows Task Manager. Scan again to start a new session.

This build uses manual action selection. The Ollama option records a preference for future routed requests. There is no automatic forwarding of screenshots or keys. Elevated windows, protected surfaces, and apps without accessible controls may block capture or input.

## Local companion and Gemini Live · Phases 4 and 5

1. Install the Android debug APK from the same CI run. Put both devices on a trusted private IPv4 LAN. Allow OpenDive through the Windows firewall on private networks only.
2. Expand the desktop orb, select the PC's LAN address and choose **Pair phone**. Anyone with this QR can authorize actions during the session. Keep it private. On Android choose **Scan QR code** and allow camera access. If multicast discovery fails, the app uses the QR address. You can also enter a private IPv4 address before scanning.
3. The code contains a single-use token and an ephemeral TLS certificate. It expires after two minutes. Only the service name and network endpoint are advertised by mDNS. Android verifies the TLS hostname and public key before sending the token. Leaving the app stops the microphone and disconnects. Scan a fresh code to reconnect.
4. Choose **Talk** on either device and grant microphone access. One microphone streams at a time. The PC sends audio to Gemini Live using the key in Windows Credential Manager. The key never goes to the phone. Speak during playback to interrupt or choose **Mute** to end voice. Use headphones in noisy rooms. Gemini Live availability and quotas depend on your key.
5. Try a harmless action from the desktop. Tier 2 and 3 cards share one 30-second decision across devices. Only the first valid response counts. The PC checks the target before acting. Voice chat has no automatic input privileges. **Stop all**, desktop **Stop**, or **Ctrl+Shift+Esc** cancels voice, revokes pairing and stops pending work.
6. Send plain text explicitly with **Send clipboard** on either device. Inspect the received text and choose **Copy** to replace the destination clipboard. The limit is 16 KiB in UTF-8. There is no background clipboard reader.

For a device smoke test, also try an expired code, deny a request, interrupt a long response from each microphone and stop during a pending action. Automated tests use loopback WSS and mocked Gemini frames without a live API key.
