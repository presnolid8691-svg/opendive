package com.opendive.companion

import android.annotation.SuppressLint
import android.media.*
import android.media.audiofx.AcousticEchoCanceler
import android.util.Base64
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel
import org.json.JSONObject
import kotlin.math.max

/** Foreground only. 20 ms mono capture, 24 kHz streaming playback. */
class Audio(private val bridge: Bridge) {
    private val scope = CoroutineScope(Dispatchers.IO + SupervisorJob())
    private val queue = Channel<Pair<Long, ByteArray>>(32)
    private var generation = 0L
    private var playingUntil = 0L
    private var track: AudioTrack? = null
    private var recorder: AudioRecord? = null
    private var capture: Job? = null
    private var echo: AcousticEchoCanceler? = null

    @SuppressLint("MissingPermission")
    fun start(onFailure: () -> Unit) {
        val encoding = AudioFormat.ENCODING_PCM_16BIT
        val mono = AudioFormat.CHANNEL_IN_MONO
        val mic = AudioRecord(MediaRecorder.AudioSource.VOICE_COMMUNICATION, 16000, mono,
            encoding, max(3200, AudioRecord.getMinBufferSize(16000, mono, encoding)))
        recorder = mic
        if (AcousticEchoCanceler.isAvailable()) {
            echo = AcousticEchoCanceler.create(mic.audioSessionId)?.apply { setEnabled(true) }
        }
        val speaker = AudioTrack.Builder()
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
            .setAudioFormat(AudioFormat.Builder().setEncoding(encoding).setSampleRate(24000)
                .setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build())
            .setBufferSizeInBytes(max(4800, AudioTrack.getMinBufferSize(24000, AudioFormat.CHANNEL_OUT_MONO, encoding)))
            .build()
        track = speaker
        speaker.play()
        mic.startRecording()
        check(bridge.send("VOICE_START"))
        scope.launch {
            for ((epoch, data) in queue) {
                var offset = 0
                while (isActive && offset < data.size) {
                    val n = synchronized(this@Audio) {
                        if (epoch != generation) -1
                        else speaker.write(data, offset, data.size - offset, AudioTrack.WRITE_NON_BLOCKING)
                    }
                    if (n < 0) break
                    if (n == 0) delay(5) else offset += n
                }
            }
        }
        capture = scope.launch {
            val samples = ShortArray(320)
            var loudFrames = 0
            try {
                while (isActive) {
                    val n = mic.read(samples, 0, samples.size)
                    if (!isActive) break
                    check(n > 0)
                    var power = 0L
                    val bytes = ByteArray(n * 2)
                    for (i in 0 until n) {
                        val s = samples[i].toInt()
                        power += s * s
                        bytes[i * 2] = s.toByte()
                        bytes[i * 2 + 1] = (s shr 8).toByte()
                    }
                    loudFrames = if (power / n > 1200L * 1200) loudFrames + 1 else 0
                    if (loudFrames >= 2 && interrupt(true)) bridge.send("AUDIO_BARGE_IN")
                    check(bridge.send("AUDIO_CHUNK", JSONObject().put("codec", "PCM")
                        .put("sample_rate_hz", 16000).put("data_b64", Base64.encodeToString(bytes, Base64.NO_WRAP))))
                }
            } catch (_: Exception) {
                if (isActive) onFailure()
            }
        }
        capture?.invokeOnCompletion { mic.release() }
    }

    @Synchronized fun play(data: ByteArray) {
        if (queue.trySend(generation to data).isSuccess) {
            playingUntil = max(System.nanoTime(), playingUntil) + data.size * 1_000_000_000L / 48000
        }
    }

    @Synchronized fun interrupt(onlyPlaying: Boolean = false): Boolean {
        if (onlyPlaying && System.nanoTime() >= playingUntil) return false
        generation++
        playingUntil = 0
        while (queue.tryReceive().isSuccess) { /* discard queued speech */ }
        track?.apply { pause(); flush(); play() }
        return true
    }

    @Synchronized fun stop() {
        generation++
        scope.cancel()
        queue.close()
        runCatching { recorder?.stop() }
        // Capture owns release once launched, even if cancelled before its first read.
        if (capture == null) recorder?.release()
        recorder = null
        echo?.release()
        track?.release()
        track = null
    }
}
