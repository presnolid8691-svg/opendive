# opendive
OpenDive — Free real-time audio-visual Desktop (.exe) and Android (.apk) AI assistant powered by Google Gemini API (BYOK)

## Windows desktop · Phases 2 and 3

1. Install the NSIS build from the Windows CI artifact. Create a key in [Google AI Studio](https://aistudio.google.com/apikey) and paste it in the setup window. The app checks the models endpoint before writing to Windows Credential Manager. No key is needed for tests.
2. Click the floating orb to expand it. Put an app such as Notepad immediately behind the HUD and choose **Scan foreground window**. The HUD hides while OpenDive takes an MSS-style GDI snapshot and reads up to 100 visible UI Automation controls. Screenshots and marks stay local. Other windows overlapping the capture area may appear in the image.
3. Select a number or use the target list. Scroll uses signed wheel ticks. Drag requires a different destination. Typing clicks a field first and checks focus before sending Unicode input. Use **Preview action** only when ready to act. Ordinary scrolling proceeds automatically after a brief highlight.
4. Review Tier 2 and 3 requests on the HUD. Denial, expiry after 30 seconds, or a changed target prevents dispatch. The separate overlay is click-through. **Ctrl+Shift+Esc** cancels the session globally and may also open Windows Task Manager. Scan again to start a new session.

This build uses manual action selection. Voice streaming and pairing are scheduled for Phase 4. The Ollama option records a preference for future routed requests. There is no automatic forwarding of screenshots or keys. Elevated windows, protected surfaces, and apps without accessible controls may block capture or input.
