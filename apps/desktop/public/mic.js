// The context runs at 16 kHz. Web Audio resamples the hardware stream.
class Microphone extends AudioWorkletProcessor {
  frame = new Int16Array(320);
  offset = 0;
  process(inputs) {
    for (const value of inputs[0]?.[0] ?? []) {
      this.frame[this.offset++] = Math.max(-32768, Math.min(32767, value * 32768));
      if (this.offset === this.frame.length) {
        this.port.postMessage(this.frame);
        this.offset = 0;
      }
    }
    return true;
  }
}
registerProcessor("microphone", Microphone);
