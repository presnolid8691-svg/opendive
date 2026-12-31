package com.opendive.companion

import android.Manifest
import android.content.ClipData
import android.content.ClipboardManager
import android.net.nsd.NsdManager
import android.os.Bundle
import android.util.Base64
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import org.json.JSONObject

private data class CardRequest(val id: String, val tier: Int, val summary: String)
private data class Screen(
    val status: String = "Unpaired", val paired: Boolean = false,
    val mic: Boolean = false, val approval: CardRequest? = null,
    val incoming: String? = null
)

class MainActivity : ComponentActivity() {
    private val state = MutableStateFlow(Screen())
    private var bridge: Bridge? = null
    private var audio: Audio? = null
    private var connecting: Job? = null
    private var expiry: Job? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            MaterialTheme(colorScheme = darkColorScheme(
                primary = Color(0xFF5EEAD4), background = Color(0xFF091A24)
            )) {
                Surface(color = MaterialTheme.colorScheme.background) { CompanionScreen() }
            }
        }
    }

    override fun onStop() {
        disconnect("Scan a new code to reconnect")
        super.onStop()
    }

    private fun disconnect(reason: String) {
        connecting?.cancel()
        expiry?.cancel()
        audio?.stop()
        audio = null
        bridge?.close()
        bridge = null
        state.value = Screen(reason)
    }

    private fun connect(raw: String?, manual: String) {
        disconnect("Finding desktop…")
        connecting = lifecycleScope.launch {
            try {
                val invite = Invitation(requireNotNull(raw))
                val ip = invite.resolve(getSystemService(NsdManager::class.java) ?: error("NSD"), manual)
                lateinit var link: Bridge
                link = Bridge(invite) { type, payload ->
                    lifecycleScope.launch {
                        if (bridge === link) {
                            runCatching { receive(type, payload) }.onFailure { disconnect("Invalid desktop message") }
                        }
                    }
                }
                bridge = link
                link.connect(ip)
                delay(15000)
                if (!state.value.paired) disconnect("Pairing timed out")
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                disconnect("Check your QR code and local address")
            }
        }
    }

    private fun receive(type: String, p: JSONObject) {
        when (type) {
            "PAIR_ACK" -> state.value = Screen("Connected", paired = true)
            "CLOSED" -> disconnect("Disconnected · scan a fresh code")
            "ACTION_APPROVAL_REQUEST" -> {
                val card = CardRequest(p.getString("action_id"), p.getInt("tier"), p.getString("summary"))
                require(card.tier in 2..3)
                val lifetime = p.getLong("timeout_ms").coerceIn(1, 30000)
                expiry?.cancel()
                state.value = state.value.copy(approval = card)
                expiry = lifecycleScope.launch {
                    delay(lifetime)
                    if (state.value.approval == card) state.value = state.value.copy(approval = null)
                }
            }
            "ACTION_APPROVAL_RESPONSE" -> if (p.getString("decision") == "KILL_ALL") disconnect("Stopped")
            "AGENT_STATE" -> when (p.getString("state")) {
                "IDLE" -> state.value = state.value.copy(approval = null)
                "LISTENING" -> if (audio != null) state.value = state.value.copy(status = "Listening")
            }
            "CLIPBOARD_SYNC" -> state.value = state.value.copy(incoming = p.getString("text"))
            "AUDIO_BARGE_IN" -> audio?.interrupt()
            "AUDIO_CHUNK" -> {
                require(p.getInt("sample_rate_hz") == 24000 && p.getString("codec") == "PCM")
                audio?.play(Base64.decode(p.getString("data_b64"), Base64.DEFAULT))
            }
            "VOICE_STOP" -> stopMic("Voice ended · check desktop")
        }
    }

    private fun startMic() {
        val mic = Audio(bridge ?: return)
        audio = mic
        runCatching {
            mic.start { runOnUiThread { if (audio === mic) stopMic("Microphone unavailable", true) } }
            state.value = state.value.copy(mic = true, status = "Starting Gemini…")
        }.onFailure { stopMic("Microphone unavailable", true) }
    }

    private fun stopMic(note: String, notify: Boolean = false) {
        audio?.stop()
        audio = null
        if (notify) bridge?.send("VOICE_STOP")
        state.value = state.value.copy(mic = false, status = note)
    }

    private fun decide(id: String, decision: String) {
        if (bridge?.send("ACTION_APPROVAL_RESPONSE",
            JSONObject().put("action_id", id).put("decision", decision)) != true) {
            disconnect("Decision failed · use desktop")
            return
        }
        state.value = state.value.copy(approval = null)
        if (decision == "KILL_ALL") stopMic("Stopping…")
    }

    @Composable
    private fun CompanionScreen() {
        val screen by state.collectAsStateWithLifecycle()
        var manual by remember { mutableStateOf("") }
        var scanning by remember { mutableStateOf(false) }
        val camera = rememberLauncherForActivityResult(RequestPermission()) {
            scanning = it
            if (!it) state.value = Screen("Camera permission required")
        }
        val microphone = rememberLauncherForActivityResult(RequestPermission()) {
            if (it) startMic() else state.value = state.value.copy(status = "Microphone permission required")
        }
        val clipboard = getSystemService(ClipboardManager::class.java)
        Column(Modifier.fillMaxSize().systemBarsPadding().verticalScroll(rememberScrollState()).padding(24.dp),
            horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(18.dp)) {
            Text("OpenDive", style = MaterialTheme.typography.headlineLarge)
            Text(screen.status, color = MaterialTheme.colorScheme.primary)
            if (!screen.paired) {
                if (scanning) {
                    Scanner { raw -> scanning = false; connect(raw, manual) }
                    TextButton(onClick = { scanning = false }) { Text("Cancel") }
                } else {
                    Text("Open Pair phone on your desktop. Join the same Wi-Fi and scan the code within two minutes.")
                    OutlinedTextField(manual, { manual = it }, singleLine = true,
                        label = { Text("Desktop IPv4 · optional") })
                    Button(onClick = { camera.launch(Manifest.permission.CAMERA) }) { Text("Scan QR code") }
                }
                return@Column
            }
            screen.approval?.let { card ->
                Card(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        Text("Tier ${card.tier} · Review action", color = Color(0xFFFBBF24))
                        Text(card.summary)
                        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            OutlinedButton(onClick = { decide(card.id, "DENY") }) { Text("Deny") }
                            Button(onClick = { decide(card.id, "APPROVE") }) { Text("Approve once") }
                        }
                    }
                }
            }
            Button(shape = CircleShape, modifier = Modifier.size(132.dp), onClick = {
                if (screen.mic) stopMic("Connected", true) else microphone.launch(Manifest.permission.RECORD_AUDIO)
            }) { Text(if (screen.mic) "Mute" else "Talk") }
            Text("Voice goes to Gemini through your PC. Speak to interrupt.")
            OutlinedButton(onClick = {
                val text = clipboard?.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.text?.toString()
                val success = text != null && text.toByteArray().size <= 16384 &&
                    bridge?.send("CLIPBOARD_SYNC", JSONObject().put("text", text)) == true
                state.value = screen.copy(status = if (success) "Sent" else "Choose text up to 16 KiB")
            }) { Text("Send clipboard to PC") }
            screen.incoming?.let { text ->
                Text(text, maxLines = 4)
                Button(onClick = {
                    clipboard?.setPrimaryClip(ClipData.newPlainText("OpenDive", text))
                    state.value = screen.copy(incoming = null)
                }) { Text("Copy from PC") }
            }
            Button(onClick = { decide(screen.approval?.id.orEmpty(), "KILL_ALL") },
                colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.error)) {
                Text("Stop all")
            }
            TextButton(onClick = { disconnect("Unpaired") }) { Text("Disconnect") }
        }
    }
}
