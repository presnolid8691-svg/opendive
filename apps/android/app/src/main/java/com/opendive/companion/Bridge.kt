package com.opendive.companion

import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.util.Base64
import java.net.InetAddress
import java.net.Proxy
import java.security.KeyStore
import java.security.MessageDigest
import java.security.cert.CertificateFactory
import java.security.cert.X509Certificate
import java.util.UUID
import java.util.concurrent.TimeUnit
import javax.net.ssl.SSLContext
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.X509TrustManager
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.*
import org.json.JSONObject
import kotlin.coroutines.resume

private const val HOST = "opendive.local"

private fun lan(value: String): InetAddress {
    val bytes = value.split(".")
    require(bytes.size == 4 && bytes.all { it.length in 1..3 && it.toInt() in 0..255 })
    return InetAddress.getByAddress(bytes.map { it.toInt().toByte() }.toByteArray())
        .also { require(it.isSiteLocalAddress) }
}

class Invitation(raw: String) {
    private val qr = JSONObject(raw)
    val address = lan(qr.getString("host"))
    val service = qr.getString("service")
    val token = qr.getString("token")
    val port = qr.getInt("port")
    val cert = CertificateFactory.getInstance("X.509").generateCertificate(
        Base64.decode(qr.getString("certificate"), Base64.DEFAULT).inputStream()
    ) as X509Certificate
    val pin = Base64.encodeToString(
        MessageDigest.getInstance("SHA-256").digest(cert.publicKey.encoded), Base64.NO_WRAP
    )

    init {
        require(qr.getInt("v") == 1 && service.startsWith("OpenDive-") && port in 1..65535)
        require(pin == qr.getString("pin") && UUID.fromString(token).version() == 4)
        cert.checkValidity()
    }

    // NSD is only an address hint. Both QR and manual connections use the same TLS trust root.
    @Suppress("DEPRECATION")
    suspend fun resolve(manager: NsdManager, manual: String): InetAddress {
        if (manual.isNotBlank()) return lan(manual.trim())
        return withTimeoutOrNull(2500) {
            suspendCancellableCoroutine<InetAddress> { continuation ->
                val listener = object : NsdManager.DiscoveryListener {
                    override fun onServiceFound(info: NsdServiceInfo) {
                        val discovery = this
                        if (info.serviceName != service || !continuation.isActive) return
                        runCatching {
                            manager.resolveService(info, object : NsdManager.ResolveListener {
                                override fun onResolveFailed(s: NsdServiceInfo, code: Int) {}
                                override fun onServiceResolved(s: NsdServiceInfo) {
                                    val ip = s.host ?: return
                                    if (ip == address && s.port == port && continuation.isActive) {
                                        runCatching { manager.stopServiceDiscovery(discovery) }
                                        continuation.resume(ip)
                                    }
                                }
                            })
                        }
                    }
                    override fun onServiceLost(info: NsdServiceInfo) {}
                    override fun onDiscoveryStarted(t: String) {}
                    override fun onDiscoveryStopped(t: String) {}
                    override fun onStartDiscoveryFailed(t: String, code: Int) {}
                    override fun onStopDiscoveryFailed(t: String, code: Int) {}
                }
                runCatching { manager.discoverServices("_opendive._tcp.", NsdManager.PROTOCOL_DNS_SD, listener) }
                continuation.invokeOnCancellation { runCatching { manager.stopServiceDiscovery(listener) } }
            }
        } ?: address
    }
}

fun WebSocket.post(type: String, payload: JSONObject = JSONObject()): Boolean =
    send(JSONObject().put("v", 1).put("id", UUID.randomUUID().toString())
        .put("ts", System.currentTimeMillis()).put("type", type).put("payload", payload).toString())

class Bridge(private val invite: Invitation, private val receive: (String, JSONObject) -> Unit) :
    WebSocketListener() {
    private var authenticated = false
    private var socket: WebSocket? = null

    fun connect(ip: InetAddress) {
        val store = KeyStore.getInstance(KeyStore.getDefaultType()).apply {
            load(null)
            setCertificateEntry("desktop", invite.cert)
        }
        val trust = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm())
            .apply { init(store) }.trustManagers.filterIsInstance<X509TrustManager>().single()
        val tls = SSLContext.getInstance("TLS").apply { init(null, arrayOf(trust), null) }
        val client = OkHttpClient.Builder()
            .sslSocketFactory(tls.socketFactory, trust)
            .certificatePinner(CertificatePinner.Builder().add(HOST, "sha256/" + invite.pin).build())
            .dns(object : Dns {
                override fun lookup(hostname: String): List<InetAddress> {
                    require(hostname == HOST)
                    return listOf(ip)
                }
            })
            .proxy(Proxy.NO_PROXY).followRedirects(false).followSslRedirects(false)
            .pingInterval(10, TimeUnit.SECONDS).build()
        socket = client.newWebSocket(Request.Builder().url("wss://$HOST:${invite.port}/").build(), this)
    }

    fun send(type: String, payload: JSONObject = JSONObject()) = socket?.post(type, payload) == true
    fun close() { socket?.cancel() }

    override fun onOpen(webSocket: WebSocket, response: Response) {
        webSocket.post("PAIR_HANDSHAKE", JSONObject().put("token", invite.token)
            .put("device_name", Build.MODEL.take(32)).put("public_key", invite.pin))
    }
    override fun onMessage(webSocket: WebSocket, text: String) {
        runCatching {
            require(text.length <= 98304)
            val envelope = JSONObject(text)
            require(envelope.getInt("v") == 1 && UUID.fromString(envelope.getString("id")).version() == 4)
            val type = envelope.getString("type")
            val payload = envelope.getJSONObject("payload")
            if (!authenticated) {
                require(type == "PAIR_ACK" && payload.getString("public_key") == invite.pin)
                authenticated = true
            }
            receive(type, payload)
        }.onFailure { webSocket.cancel() }
    }
    override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
        webSocket.close(1000, null)
        receive("CLOSED", JSONObject())
    }
    override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
        receive("CLOSED", JSONObject())
    }
}
