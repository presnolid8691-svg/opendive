import { invoke } from "@tauri-apps/api/core";

export function media(type: string, payload = {}) {
  return invoke<void>("media", { msg: { type, payload } });
}

export type Playback = { type: string; payload: { data_b64: string } };

export class Voice {
  private context = new AudioContext({ sampleRate: 16000 });
  private stream?: MediaStream;
  private sources = new Set<AudioBufferSourceNode>();
  private next = 0;
  private closed = false;
  private loud = 0;

  async start() {
    await this.context.resume();
    await this.context.audioWorklet.addModule("/mic.js");
    const stream = await navigator.mediaDevices.getUserMedia({
      audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true },
    });
    if (this.closed) {
      stream.getTracks().forEach((t) => t.stop());
      return;
    }
    this.stream = stream;
    const node = new AudioWorkletNode(this.context, "microphone");
    await media("VOICE_START");
    if (this.closed) return;
    node.port.onmessage = ({ data }: MessageEvent<Int16Array>) => {
      if (this.closed) return;
      const power = data.reduce((sum, n) => sum + n * n, 0) / data.length;
      this.loud = power > 1200 ** 2 ? this.loud + 1 : 0;
      if (this.loud >= 2 && this.sources.size) {
        this.interrupt();
        void media("AUDIO_BARGE_IN").catch(() => this.close());
      }
      void media("AUDIO_CHUNK", {
        codec: "PCM",
        sample_rate_hz: 16000,
        data_b64: btoa(String.fromCharCode(...new Uint8Array(data.buffer))),
      }).catch(() => this.close());
    };
    this.context.createMediaStreamSource(stream).connect(node).connect(this.context.destination);
  }

  play({ type, payload }: Playback) {
    if (this.closed) return;
    if (type === "AUDIO_BARGE_IN") return this.interrupt();
    if (type !== "AUDIO_CHUNK") return;
    const bytes = Uint8Array.from(atob(payload.data_b64), (c) => c.charCodeAt(0));
    const pcm = new Int16Array(bytes.buffer);
    const buffer = this.context.createBuffer(1, pcm.length, 24000);
    buffer.copyToChannel(Float32Array.from(pcm, (x) => x / 32768), 0);
    const source = this.context.createBufferSource();
    source.buffer = buffer;
    source.connect(this.context.destination);
    source.onended = () => this.sources.delete(source);
    this.sources.add(source);
    this.next = Math.max(this.context.currentTime, this.next);
    source.start(this.next);
    this.next += buffer.duration;
  }

  private interrupt() {
    for (const source of this.sources) source.stop();
    this.sources.clear();
    this.next = 0;
  }

  close() {
    if (this.closed) return;
    this.closed = true;
    this.interrupt();
    this.stream?.getTracks().forEach((t) => t.stop());
    void this.context.close();
  }
}
