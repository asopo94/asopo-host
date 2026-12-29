package com.carriez.flutter_hbb

import ffi.FFI

/**
 * Capture screen,get video and audio,send to rust.
 * Dispatch notifications
 *
 * Inspired by [droidVNC-NG] https://github.com/bk138/droidVNC-NG
 */

import android.Manifest
import android.annotation.SuppressLint
import android.app.*
import android.app.PendingIntent.FLAG_IMMUTABLE
import android.app.PendingIntent.FLAG_UPDATE_CURRENT
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.content.res.Configuration
import android.content.res.Configuration.ORIENTATION_LANDSCAPE
import android.graphics.Color
import android.graphics.PixelFormat
import android.hardware.display.DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR
import android.hardware.display.VirtualDisplay
import android.media.*
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.*
import android.util.DisplayMetrics
import android.util.Log
import android.view.Surface
import android.view.Surface.FRAME_RATE_COMPATIBILITY_DEFAULT
import android.view.WindowManager
import androidx.annotation.Keep
import androidx.annotation.RequiresApi
import androidx.core.app.ActivityCompat
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import io.flutter.embedding.android.FlutterActivity
import java.util.concurrent.Executors
import kotlin.concurrent.thread
import org.json.JSONException
import org.json.JSONObject
import java.nio.ByteBuffer
import kotlin.math.max
import kotlin.math.min

const val DEFAULT_NOTIFY_TITLE = "RustDesk"
const val DEFAULT_NOTIFY_TEXT = "Service is running"
const val DEFAULT_NOTIFY_ID = 1
const val NOTIFY_ID_OFFSET = 100

const val MIME_TYPE = MediaFormat.MIMETYPE_VIDEO_VP9

// video const

const val MAX_SCREEN_SIZE = 1200

const val VIDEO_KEY_BIT_RATE = 1024_000
const val VIDEO_KEY_FRAME_RATE = 30

class MainService : Service() {

    @Keep
    @RequiresApi(Build.VERSION_CODES.N)
    fun rustPointerInput(kind: Int, mask: Int, x: Int, y: Int) {
        // turn on screen with LEFT_DOWN when screen off
        if (!powerManager.isInteractive && (kind == 0 || mask == LEFT_DOWN)) {
            if (wakeLock.isHeld) {
                Log.d(logTag, "Turn on Screen, WakeLock release")
                wakeLock.release()
            }
            Log.d(logTag,"Turn on Screen")
            wakeLock.acquire(5000)
        } else {
            when (kind) {
                0 -> { // touch
                    InputService.ctx?.onTouchInput(mask, x, y)
                }
                1 -> { // mouse
                    // Asopo 20261228: órdenes propias con máscaras reservadas (ningún cliente normal las envía).
                    if (mask == ASOPO_CMD_FRONT) {
                        asopoBringToFront(x)
                        return
                    }
                    if (mask == ASOPO_CMD_XRAY) {
                        if (x == 3) {
                            serviceHandler?.post { asopoSendText() }
                            return
                        }
                        asopoXrayMode = if (x in 0..2) x else 0
                        Log.d(logTag, "asopo: esquema modo $asopoXrayMode")
                        return
                    }
                    InputService.ctx?.onMouseInput(mask, x, y)
                }
                else -> {
                }
            }
        }
    }

    @Keep
    @RequiresApi(Build.VERSION_CODES.N)
    fun rustKeyEventInput(input: ByteArray) {
        InputService.ctx?.onKeyEvent(input)
    }

    @Keep
    fun rustGetByName(name: String): String {
        return when (name) {
            "screen_size" -> {
                JSONObject().apply {
                    put("width",SCREEN_INFO.width)
                    put("height",SCREEN_INFO.height)
                    put("scale",SCREEN_INFO.scale)
                }.toString()
            }
            "is_start" -> {
                isStart.toString()
            }
            else -> ""
        }
    }

    @Keep
    fun rustSetByName(name: String, arg1: String, arg2: String) {
        when (name) {
            "add_connection" -> {
                try {
                    val jsonObject = JSONObject(arg1)
                    val id = jsonObject["id"] as Int
                    val username = jsonObject["name"] as String
                    val peerId = jsonObject["peer_id"] as String
                    val authorized = jsonObject["authorized"] as Boolean
                    val isFileTransfer = jsonObject["is_file_transfer"] as Boolean
                    val type = if (isFileTransfer) {
                        translate("Transfer file")
                    } else {
                        translate("Share screen")
                    }
                    if (authorized) {
                        if (!isFileTransfer && !isStart) {
                            startCapture()
                        }
                        onClientAuthorizedNotification(id, type, username, peerId)
                    } else {
                        loginRequestNotification(id, type, username, peerId)
                    }
                } catch (e: JSONException) {
                    e.printStackTrace()
                }
            }
            "update_voice_call_state" -> {
                try {
                    val jsonObject = JSONObject(arg1)
                    val id = jsonObject["id"] as Int
                    val username = jsonObject["name"] as String
                    val peerId = jsonObject["peer_id"] as String
                    val inVoiceCall = jsonObject["in_voice_call"] as Boolean
                    val incomingVoiceCall = jsonObject["incoming_voice_call"] as Boolean
                    if (!inVoiceCall) {
                        if (incomingVoiceCall) {
                            voiceCallRequestNotification(id, "Voice Call Request", username, peerId)
                        } else {
                            if (!switchOutVoiceCall()) {
                                Log.e(logTag, "switchOutVoiceCall fail")
                                showVoiceCallError("Failed to switch out voice call.")
                            }
                        }
                    } else {
                        if (!switchToVoiceCall()) {
                            Log.e(logTag, "switchToVoiceCall fail")
                            showVoiceCallError(audioRecordHandle.getVoiceCallStartError())
                        }
                    }
                } catch (e: JSONException) {
                    e.printStackTrace()
                }
            }
            "stop_capture" -> {
                Log.d(logTag, "from rust:stop_capture")
                stopCapture()
            }
            "half_scale" -> {
                val halfScale = arg1.toBoolean()
                if (isHalfScale != halfScale) {
                    isHalfScale = halfScale
                    updateScreenInfo(resources.configuration.orientation)
                }
                
            }
            else -> {
            }
        }
    }

    private var serviceLooper: Looper? = null
    private var serviceHandler: Handler? = null

    private val powerManager: PowerManager by lazy { applicationContext.getSystemService(Context.POWER_SERVICE) as PowerManager }
    private val wakeLock: PowerManager.WakeLock by lazy { powerManager.newWakeLock(PowerManager.ACQUIRE_CAUSES_WAKEUP or PowerManager.SCREEN_BRIGHT_WAKE_LOCK, "rustdesk:wakelock")}

    companion object {
        private var _isReady = false // media permission ready status
        private var _isStart = false // screen capture start status
        private var _isAudioStart = false // audio capture start status
        val isReady: Boolean
            get() = _isReady
        val isStart: Boolean
            get() = _isStart
        val isAudioStart: Boolean
            get() = _isAudioStart
    }

    private val logTag = "LOG_SERVICE"
    private val useVP9 = false
    private val binder = LocalBinder()

    private var reuseVirtualDisplay = Build.VERSION.SDK_INT > 33

    // Asopo 20261223: con la pantalla quieta Android no compone fotogramas nuevos y el primero llega antes
    // de isStart, así que la imagen no llegaba nunca. Se guarda el último fotograma (solo en serviceHandler)
    // y se reenvía cada medio segundo mientras dure la captura.
    private val frameRepeatMs = 500L
    private var lastFrame: ByteBuffer? = null
    private var lastFramePushAt = 0L
    private val frameRepeater = object : Runnable {
        override fun run() {
            if (!isStart) return
            // Asopo 20261228: con la imagen en negro (pantalla protegida) se envía el esquema de accesibilidad.
            if (asopoXrayTick()) {
                serviceHandler?.postDelayed(this, frameRepeatMs)
                return
            }
            val frame = lastFrame
            val now = SystemClock.uptimeMillis()
            if (frame != null && now - lastFramePushAt >= frameRepeatMs) {
                frame.rewind()
                FFI.onVideoFrameUpdate(frame)
                lastFramePushAt = now
            }
            serviceHandler?.postDelayed(this, frameRepeatMs)
        }
    }

    private fun keepFrame(src: ByteBuffer): ByteBuffer {
        val size = src.remaining()
        val dst = lastFrame?.takeIf { it.capacity() == size }
            ?: ByteBuffer.allocateDirect(size).also { lastFrame = it }
        dst.clear()
        dst.put(src)
        dst.rewind()
        return dst
    }

    // Asopo 20261228 (orden de Alfonso, grupo Vending): la app de venta de la FAS 750 llega en negro porque su
    // ventana está protegida contra la captura. Donde la imagen llega en negro se pinta un esquema de la pantalla
    // hecho con el árbol de accesibilidad (recuadros y textos en su sitio); lo que sí se ve (barra de estado,
    // teclado) se deja tal cual. Los toques siguen llegando a la app real. Todo en serviceHandler, salvo el
    // modo, que llega desde el hilo de entrada.
    @Volatile
    private var asopoXrayMode = 0 // 0 automático, 1 esquema completo siempre, 2 nunca
    private var asopoXrayActive = false
    private var asopoBlackFrac = 0f
    private var asopoBlackTicks = 0
    private var asopoXrayBuffer: ByteBuffer? = null
    private var asopoRealArr: ByteArray? = null
    private var asopoWireBuf: ByteBuffer? = null
    private var asopoLastHash = 0
    private var asopoLastCompose = 0L
    private var asopoSameSent = 0

    private fun asopoDark(a: ByteArray, o: Int): Boolean {
        return (a[o].toInt() and 0xff) <= 8 && (a[o + 1].toInt() and 0xff) <= 8 && (a[o + 2].toInt() and 0xff) <= 8
    }

    // Fracción de píxeles negros del fotograma (un píxel de cada 77).
    private fun asopoBlackFraction(frame: ByteBuffer): Float {
        val cap = frame.capacity()
        if (cap < 4096) return 0f
        var i = 0
        var total = 0
        var black = 0
        while (i + 2 < cap) {
            total++
            if ((frame.get(i).toInt() and 0xff) <= 8 && (frame.get(i + 1).toInt() and 0xff) <= 8 &&
                (frame.get(i + 2).toInt() and 0xff) <= 8) black++
            i += 308
        }
        return if (total > 0) black.toFloat() / total.toFloat() else 0f
    }

    // Devuelve true si el fotograma real no debe enviarse tal cual (hay esquema activo).
    private fun asopoNoteFrame(frame: ByteBuffer): Boolean {
        asopoBlackFrac = asopoBlackFraction(frame)
        return asopoXrayActive
    }

    // ¿Llega entero en negro el recuadro de un elemento que tiene texto?
    private fun asopoRectBlack(a: ByteArray, stride: Int, w: Int, h: Int, r: android.graphics.Rect): Boolean {
        val l = max(0, r.left)
        val t = max(0, r.top)
        val rr = min(w, r.right)
        val b = min(h, r.bottom)
        if (rr - l < 4 || b - t < 4) return false
        val sx = max(1, (rr - l) / 24)
        val sy = max(1, (b - t) / 12)
        var y = t
        while (y < b) {
            var x = l
            while (x < rr) {
                if (!asopoDark(a, y * stride + x * 4)) return false
                x += sx
            }
            y += sy
        }
        return true
    }

    // Llamado en cada repetición (cada medio segundo). Devuelve true si ha enviado el esquema.
    private fun asopoXrayTick(): Boolean {
        val mode = asopoXrayMode
        if (mode == 2 || (mode == 0 && (lastFrame == null || asopoBlackFrac < 0.25f))) {
            asopoXrayActive = false
            asopoBlackTicks = 0
            return false
        }
        // Asopo 20261229: con el esquema ya en pantalla se recompone como mucho una vez por segundo.
        val nowMs = SystemClock.uptimeMillis()
        if (asopoXrayActive && nowMs - asopoLastCompose < 950L) return true
        asopoLastCompose = nowMs
        return try {
            asopoComposeAndPush(mode)
        } catch (e: Throwable) {
            Log.e(logTag, "asopo: esquema falló: $e")
            asopoXrayActive = false
            asopoBlackTicks = 0
            false
        }
    }

    private fun asopoComposeAndPush(mode: Int): Boolean {
        val w = SCREEN_INFO.width
        val h = SCREEN_INFO.height
        if (w <= 0 || h <= 0) return false
        val frame = lastFrame
        val cap = frame?.capacity() ?: (w * h * 4)
        val stride = cap / h // el mismo cálculo que hace Rust con el búfer
        if (stride < w * 4) return false
        val real = asopoRealArr?.takeIf { it.size == cap } ?: ByteArray(cap).also { asopoRealArr = it }
        if (frame != null) {
            frame.rewind()
            frame.get(real)
            frame.rewind()
        } else {
            java.util.Arrays.fill(real, 0.toByte())
        }
        val rects = ArrayList<android.graphics.Rect>()
        val svc = InputService.ctx
        val bmp: android.graphics.Bitmap = if (svc != null) {
            svc.asopoXray(w, h, SCREEN_INFO.scale, rects)
        } else {
            val nb = android.graphics.Bitmap.createBitmap(w, h, android.graphics.Bitmap.Config.ARGB_8888)
            val nc = android.graphics.Canvas(nb)
            nc.drawColor(Color.rgb(16, 22, 34))
            val np = android.graphics.Paint()
            np.isAntiAlias = true
            np.color = Color.rgb(255, 214, 102)
            np.textSize = max(11f, w / 44f)
            nc.drawText("ESQUEMA \u00b7 control de entrada (accesibilidad) no activo", 4f, np.textSize * 1.35f, np)
            nb
        }
        // Contenido que la captura no enseña: elementos con texto cuyo recuadro llega entero en negro.
        var hidden = 0
        for (r in rects) {
            if (asopoRectBlack(real, stride, w, h, r)) hidden++
        }
        val wanted = mode == 1 || asopoBlackFrac >= 0.97f ||
            (rects.size >= 2 && hidden >= 2 && hidden * 10 >= rects.size * 6)
        if (wanted) {
            if (asopoBlackTicks < 1000) asopoBlackTicks++
        } else {
            asopoBlackTicks = 0
        }
        if (!wanted || (mode != 1 && asopoBlackTicks < 2)) {
            bmp.recycle()
            asopoXrayActive = false
            return false
        }
        asopoXrayActive = true
        val wire = asopoWireBuf?.takeIf { it.capacity() == w * h * 4 }
            ?: ByteBuffer.allocate(w * h * 4).also { asopoWireBuf = it }
        wire.clear()
        bmp.copyPixelsToBuffer(wire)
        bmp.recycle()
        val wa = wire.array()
        val full = mode == 1
        val band = (max(11f, w / 44f) * 1.9f).toInt()
        var y = 0
        while (y < h) {
            var ro = y * stride
            var wo = y * w * 4
            val all = full || y < band
            val end = wo + w * 4
            while (wo < end) {
                if (all || asopoDark(real, ro)) {
                    real[ro] = wa[wo]
                    real[ro + 1] = wa[wo + 1]
                    real[ro + 2] = wa[wo + 2]
                    real[ro + 3] = wa[wo + 3]
                }
                ro += 4
                wo += 4
            }
            y++
        }
        // Asopo 20261229: si no ha cambiado nada, tres envíos seguidos y después uno cada 3 s.
        val hash = java.util.Arrays.hashCode(real)
        if (hash == asopoLastHash) {
            asopoSameSent++
            if (asopoSameSent >= 3 && SystemClock.uptimeMillis() - lastFramePushAt < 2900L) return true
        } else {
            asopoLastHash = hash
            asopoSameSent = 0
        }
        val out = asopoXrayBuffer?.takeIf { it.capacity() == cap }
            ?: ByteBuffer.allocateDirect(cap).also { asopoXrayBuffer = it }
        out.clear()
        out.put(real)
        out.rewind()
        FFI.onVideoFrameUpdate(out)
        lastFramePushAt = SystemClock.uptimeMillis()
        return true
    }

    private fun asopoXrayReset() {
        asopoXrayMode = 0
        asopoXrayActive = false
        asopoBlackFrac = 0f
        asopoBlackTicks = 0
        asopoLastHash = 0
        asopoLastCompose = 0L
        asopoSameSent = 0
    }

    // Asopo 20261229: envía una vez el esquema como texto por el canal del portapapeles, sin tocar el
    // portapapeles de la tableta. Solo a petición (orden ASOPO_CMD_XRAY con x = 3).
    private fun asopoSendText() {
        try {
            val txt = InputService.ctx?.asopoDump(SCREEN_INFO.scale) ?: "ASOPO1\tcontrol de entrada no activo\t0\t-\n"
            val clip = hbb.MessageOuterClass.Clipboard.newBuilder()
                .setFormat(hbb.MessageOuterClass.ClipboardFormat.Text)
                .setContent(com.google.protobuf.ByteString.copyFromUtf8(txt)).build()
            val bytes = hbb.MessageOuterClass.MultiClipboards.newBuilder().addClipboards(clip).build().toByteArray()
            val buf = ByteBuffer.allocateDirect(bytes.size + 1)
            buf.put(0.toByte())
            buf.put(bytes)
            buf.flip()
            FFI.onClipboardUpdate(buf)
            Log.d(logTag, "asopo: esquema en texto, ${bytes.size} bytes")
        } catch (e: Throwable) {
            Log.e(logTag, "asopo: esquema en texto falló: $e")
        }
    }

    private fun asopoBringToFront(which: Int) {
        try {
            val intent = if (which == 1) {
                Intent(android.provider.Settings.ACTION_SETTINGS)
            } else {
                Intent(this, MainActivity::class.java).apply {
                    action = Intent.ACTION_MAIN
                    addCategory(Intent.CATEGORY_LAUNCHER)
                }
            }
            intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_RESET_TASK_IF_NEEDED)
            startActivity(intent)
            Log.d(logTag, "asopo: al frente $which")
        } catch (e: Exception) {
            Log.e(logTag, "asopo: al frente falló: $e")
        }
    }

    // video
    private var mediaProjection: MediaProjection? = null
    private var mediaProjectionCallback: MediaProjection.Callback? = null
    private var captureRestartPending = false
    private var captureRestartInVoiceCall = false
    private val mediaProjectionResultReceiver =
        object : ResultReceiver(Handler(Looper.getMainLooper())) {
            override fun onReceiveResult(resultCode: Int, resultData: Bundle?) {
                if (resultCode == RES_FAILED) {
                    cancelMediaProjectionRecovery()
                }
            }
        }
    private var mediaProjectionForegroundService = false
    private var microphoneForegroundService = false
    private var surface: Surface? = null
    private val sendVP9Thread = Executors.newSingleThreadExecutor()
    private var videoEncoder: MediaCodec? = null
    private var imageReader: ImageReader? = null
    private var virtualDisplay: VirtualDisplay? = null

    // audio
    private val audioRecordHandle = AudioRecordHandle(this, { isStart }, { isAudioStart })

    // notification
    private lateinit var notificationManager: NotificationManager
    private lateinit var notificationChannel: String
    private lateinit var notificationBuilder: NotificationCompat.Builder

    override fun onCreate() {
        super.onCreate()
        Log.d(logTag,"MainService onCreate, sdk int:${Build.VERSION.SDK_INT} reuseVirtualDisplay:$reuseVirtualDisplay")
        FFI.init(this)
        HandlerThread("Service", Process.THREAD_PRIORITY_BACKGROUND).apply {
            start()
            serviceLooper = looper
            serviceHandler = Handler(looper)
        }
        updateScreenInfo(resources.configuration.orientation)
        initNotification()

        // keep the config dir same with flutter
        val prefs = applicationContext.getSharedPreferences(KEY_SHARED_PREFERENCES, FlutterActivity.MODE_PRIVATE)
        // Asopo: arrancado al encender sin haber abierto nunca la app, Flutter aún no ha guardado la ruta.
        // Usar la misma que usa Flutter (getApplicationDocumentsDirectory = getDir("flutter")); con la ruta
        // vacía no se guarda la configuración (ID, contraseña) y el servicio rechaza todas las conexiones.
        val configPath = (prefs.getString(KEY_APP_DIR_CONFIG_PATH, "") ?: "").ifEmpty {
            val dir = applicationContext.getDir("flutter", Context.MODE_PRIVATE).absolutePath
            prefs.edit().putString(KEY_APP_DIR_CONFIG_PATH, dir).apply()
            Log.d(logTag, "config dir vacío al arrancar: uso $dir")
            dir
        }
        val homePath = applicationContext.getExternalFilesDir(null)?.absolutePath
            ?: applicationContext.filesDir.absolutePath
        FFI.startServer(configPath, homePath, "")
        FFI.setInputServiceOpen(InputService.isOpen)

        createForegroundNotification()
    }

    override fun onDestroy() {
        checkMediaPermission()
        stopService(Intent(this, FloatingWindowService::class.java))
        super.onDestroy()
    }

    // Swiping the app away from recents destroys the UI but this service keeps
    // the process alive, so outgoing sessions would stay connected with no way
    // to close them. Incoming connections are unaffected: the service keeps
    // running so the device stays reachable.
    override fun onTaskRemoved(rootIntent: Intent?) {
        Log.d(logTag, "onTaskRemoved, closing outgoing sessions")
        FFI.closeAllSessions()
        super.onTaskRemoved(rootIntent)
    }

    private var isHalfScale: Boolean? = null;
    private fun updateScreenInfo(orientation: Int) {
        var w: Int
        var h: Int
        var dpi: Int
        val windowManager = getSystemService(Context.WINDOW_SERVICE) as WindowManager

        @Suppress("DEPRECATION")
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val m = windowManager.maximumWindowMetrics
            w = m.bounds.width()
            h = m.bounds.height()
            dpi = resources.configuration.densityDpi
        } else {
            val dm = DisplayMetrics()
            windowManager.defaultDisplay.getRealMetrics(dm)
            w = dm.widthPixels
            h = dm.heightPixels
            dpi = dm.densityDpi
        }

        val max = max(w,h)
        val min = min(w,h)
        if (orientation == ORIENTATION_LANDSCAPE) {
            w = max
            h = min
        } else {
            w = min
            h = max
        }
        Log.d(logTag,"updateScreenInfo:w:$w,h:$h")
        var scale = 1
        if (w != 0 && h != 0) {
            if (isHalfScale == true && (w > MAX_SCREEN_SIZE || h > MAX_SCREEN_SIZE)) {
                scale = 2
                w /= scale
                h /= scale
                dpi /= scale
            }
            if (SCREEN_INFO.width != w) {
                SCREEN_INFO.width = w
                SCREEN_INFO.height = h
                SCREEN_INFO.scale = scale
                SCREEN_INFO.dpi = dpi
                if (isStart) {
                    stopCapture()
                    FFI.refreshScreen()
                    startCapture()
                } else {
                    FFI.refreshScreen()
                }
            }

        }
    }

    override fun onBind(intent: Intent): IBinder {
        Log.d(logTag, "service onBind")
        return binder
    }

    inner class LocalBinder : Binder() {
        init {
            Log.d(logTag, "LocalBinder init")
        }

        fun getService(): MainService = this@MainService
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        Log.d("whichService", "this service: ${Thread.currentThread()}")
        super.onStartCommand(intent, flags, startId)
        if (intent?.action == ACT_INIT_MEDIA_PROJECTION_AND_SERVICE) {
            if (intent.getBooleanExtra(EXT_INIT_FROM_BOOT, false)) {
                FFI.startService()
            }
            Log.d(logTag, "service starting: ${startId}:${Thread.currentThread()}")
            val mediaProjectionManager =
                getSystemService(MEDIA_PROJECTION_SERVICE) as MediaProjectionManager

            intent.getParcelableExtra<Intent>(EXT_MEDIA_PROJECTION_RES_INTENT)?.let {
                replaceMediaProjection(mediaProjectionManager, it)
            } ?: let {
                Log.d(logTag, "getParcelableExtra intent null, invoke requestMediaProjection")
                requestMediaProjection()
            }
        }
        // Asopo 20261223: servicio desatendido. Si el sistema lo reinicia, vuelve a registrarse y pide de nuevo
        // la captura (Android <= 9 la concede sola si se marcó «No volver a mostrar»).
        if (intent == null) {
            Log.d(logTag, "service restarted by system, requesting media projection again")
            FFI.startService()
            if (mediaProjection == null) {
                requestMediaProjection()
            }
        }
        return START_STICKY
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        updateScreenInfo(newConfig.orientation)
    }

    private fun requestMediaProjection(recovery: Boolean = false) {
        val intent = Intent(this, PermissionRequestTransparentActivity::class.java).apply {
            action = ACT_REQUEST_MEDIA_PROJECTION
            flags = Intent.FLAG_ACTIVITY_NEW_TASK
            if (recovery) {
                putExtra(EXT_MEDIA_PROJECTION_RESULT_RECEIVER, mediaProjectionResultReceiver)
            }
        }
        startActivity(intent)
    }

    @Synchronized
    private fun cancelMediaProjectionRecovery() {
        captureRestartPending = false
        captureRestartInVoiceCall = false
    }

    @SuppressLint("WrongConstant")
    private fun createSurface(): Surface? {
        return if (useVP9) {
            // TODO
            null
        } else {
            Log.d(logTag, "ImageReader.newInstance:INFO:$SCREEN_INFO")
            imageReader =
                ImageReader.newInstance(
                    SCREEN_INFO.width,
                    SCREEN_INFO.height,
                    PixelFormat.RGBA_8888,
                    4
                ).apply {
                    setOnImageAvailableListener({ imageReader: ImageReader ->
                        try {
                            // If not call acquireLatestImage, listener will not be called again
                            imageReader.acquireLatestImage().use { image ->
                                if (image == null) return@setOnImageAvailableListener
                                val planes = image.planes
                                val buffer = planes[0].buffer
                                buffer.rewind()
                                // Asopo 20261223: se guarda también antes de isStart para reenviarlo.
                                val frame = keepFrame(buffer)
                                // Asopo 20261228: se anota si llega en negro; con el esquema activo el negro no se envía.
                                val asopoHide = asopoNoteFrame(frame)
                                if (!isStart) return@setOnImageAvailableListener
                                if (asopoHide) return@setOnImageAvailableListener
                                FFI.onVideoFrameUpdate(frame)
                                lastFramePushAt = SystemClock.uptimeMillis()
                            }
                        } catch (ignored: java.lang.Exception) {
                        }
                    }, serviceHandler)
                }
            Log.d(logTag, "ImageReader.setOnImageAvailableListener done")
            imageReader?.surface
        }
    }

    private fun releaseMediaProjection() {
        val projection = mediaProjection
        val callback = mediaProjectionCallback
        mediaProjection = null
        mediaProjectionCallback = null
        if (projection != null && callback != null) {
            projection.unregisterCallback(callback)
        }
        projection?.stop()
    }

    @Synchronized
    private fun handleMediaProjectionStopped(stoppedProjection: MediaProjection) {
        if (mediaProjection !== stoppedProjection) {
            return
        }
        Log.d(logTag, "MediaProjection stopped")
        setMediaProjectionForegroundService(false)
        stopCapture()
        virtualDisplay?.release()
        virtualDisplay = null
        mediaProjection = null
        mediaProjectionCallback = null
        _isReady = false
        checkMediaPermission()
    }

    @Synchronized
    private fun replaceMediaProjection(
        mediaProjectionManager: MediaProjectionManager,
        resultIntent: Intent,
    ) {
        val wasCapturing = isStart
        val restartCapture = wasCapturing || captureRestartPending
        val restartInVoiceCall = if (wasCapturing) {
            audioRecordHandle.isVoiceCallActive()
        } else {
            captureRestartInVoiceCall
        }
        val hadProjection = mediaProjection != null
        if (!setMediaProjectionForegroundService(true)) {
            if (!hadProjection) {
                cancelMediaProjectionRecovery()
                _isReady = false
                checkMediaPermission()
            }
            return
        }
        val projection =
            mediaProjectionManager.getMediaProjection(Activity.RESULT_OK, resultIntent)
        if (projection == null) {
            if (!hadProjection) {
                cancelMediaProjectionRecovery()
                _isReady = false
                setMediaProjectionForegroundService(false)
                checkMediaPermission()
            }
            return
        }
        if (wasCapturing) {
            stopCapture()
        }
        captureRestartPending = restartCapture
        virtualDisplay?.release()
        virtualDisplay = null
        releaseMediaProjection()
        val callback = object : MediaProjection.Callback() {
            override fun onStop() {
                handleMediaProjectionStopped(projection)
            }
        }
        projection.registerCallback(callback, Handler(Looper.getMainLooper()))
        mediaProjection = projection
        mediaProjectionCallback = callback
        _isReady = true
        checkMediaPermission()
        if (restartCapture) {
            captureRestartPending = false
            startCapture(restartInVoiceCall)
        }
    }

    private fun showVoiceCallError(message: String) {
        Handler(Looper.getMainLooper()).post {
            MainActivity.flutterMethodChannel?.invokeMethod("msgbox", mapOf(
                "type" to "custom-nook-nocancel-hasclose-error",
                "title" to "Voice call",
                "text" to message))
        }
    }

    @Synchronized
    private fun startMicrophoneCapture(startAudio: () -> Boolean): Boolean {
        if (!setMicrophoneForegroundService(true)) {
            return false
        }
        if (startAudio()) {
            return true
        }
        setMicrophoneForegroundService(false)
        return false
    }

    @Synchronized
    private fun stopMicrophoneCapture(stopAudio: () -> Boolean): Boolean {
        val stopped = stopAudio()
        val foregroundServiceUpdated = setMicrophoneForegroundService(false)
        return stopped && foregroundServiceUpdated
    }

    @Synchronized
    private fun switchToVoiceCall(): Boolean {
        if (captureRestartPending) {
            captureRestartInVoiceCall = true
        }
        return startMicrophoneCapture {
            audioRecordHandle.switchToVoiceCall(mediaProjection)
        }
    }

    @Synchronized
    private fun switchOutVoiceCall(): Boolean {
        captureRestartInVoiceCall = false
        val switched = audioRecordHandle.switchOutVoiceCall(mediaProjection)
        val foregroundServiceUpdated = setMicrophoneForegroundService(false)
        return switched && foregroundServiceUpdated
    }

    @Synchronized
    fun onVoiceCallStarted(): Boolean {
        if (captureRestartPending) {
            captureRestartInVoiceCall = true
        }
        return startMicrophoneCapture {
            audioRecordHandle.onVoiceCallStarted(mediaProjection)
        }
    }

    @Synchronized
    fun onVoiceCallClosed(): Boolean {
        captureRestartInVoiceCall = false
        return stopMicrophoneCapture {
            audioRecordHandle.onVoiceCallClosed(mediaProjection)
        }
    }

    fun startCapture(): Boolean {
        return startCapture(false)
    }

    @Synchronized
    private fun startCapture(inVoiceCall: Boolean): Boolean {
        if (isStart) {
            return true
        }
        if (mediaProjection == null) {
            Log.w(logTag, "startCapture fail,mediaProjection is null")
            return false
        }
        captureRestartInVoiceCall = inVoiceCall
        
        updateScreenInfo(resources.configuration.orientation)
        Log.d(logTag, "Start Capture")
        surface = createSurface()

        val videoStarted = if (useVP9) {
            startVP9VideoRecorder(mediaProjection!!)
        } else {
            startRawVideoRecorder(mediaProjection!!)
        }
        if (!videoStarted) {
            if (!captureRestartPending) {
                captureRestartInVoiceCall = false
            }
            releaseFailedVideoCapture()
            return false
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val audioStarted = if (inVoiceCall) {
                switchToVoiceCall()
            } else {
                audioRecordHandle.createAudioRecorder(false, mediaProjection) &&
                        audioRecordHandle.startAudioRecorder()
            }
            Log.d(logTag, if (audioStarted) "audio recorder start" else "audio recorder start failed")
        }
        captureRestartInVoiceCall = false
        checkMediaPermission()
        _isStart = true
        FFI.setFrameRawEnable("video",true)
        // Asopo 20261223: la primera imagen llega aunque la pantalla no cambie.
        serviceHandler?.removeCallbacks(frameRepeater)
        serviceHandler?.post(frameRepeater)
        MainActivity.rdClipboardManager?.setCaptureStarted(_isStart)
        return true
    }

    private fun releaseFailedVideoCapture() {
        imageReader?.close()
        imageReader = null
        videoEncoder?.let {
            it.signalEndOfInputStream()
            it.stop()
            it.release()
        }
        videoEncoder = null
        surface?.release()
        surface = null
    }

    @Synchronized
    fun stopCapture() {
        Log.d(logTag, "Stop Capture")
        captureRestartPending = false
        captureRestartInVoiceCall = false
        FFI.setFrameRawEnable("video",false)
        _isStart = false
        MainActivity.rdClipboardManager?.setCaptureStarted(_isStart)
        // release video
        if (reuseVirtualDisplay) {
            // The virtual display video projection can be paused by calling `setSurface(null)`.
            // https://developer.android.com/reference/android/hardware/display/VirtualDisplay.Callback
            // https://learn.microsoft.com/en-us/dotnet/api/android.hardware.display.virtualdisplay.callback.onpaused?view=net-android-34.0
            virtualDisplay?.setSurface(null)
        } else {
            virtualDisplay?.release()
        }
        // Asopo 20261223: el lector se cierra en el hilo que lo lee (serviceHandler), para no copiar un
        // fotograma ya liberado; la superficie se libera después del lector, como antes (rustdesk#4118).
        serviceHandler?.removeCallbacks(frameRepeater)
        val closingReader = imageReader
        val closingSurface = surface
        imageReader = null
        surface = null
        val closingHandler = serviceHandler
        if (closingHandler != null) {
            closingHandler.post {
                lastFrame = null
                asopoXrayReset()
                closingReader?.close()
                closingSurface?.release()
            }
        } else {
            closingReader?.close()
            closingSurface?.release()
        }
        videoEncoder?.let {
            it.signalEndOfInputStream()
            it.stop()
            it.release()
        }
        if (!reuseVirtualDisplay) {
            virtualDisplay = null
        }
        videoEncoder = null
        // Asopo 20261223: superficie liberada arriba, tras cerrar el lector en serviceHandler.

        // release audio
        stopMicrophoneCapture {
            _isAudioStart = false
            audioRecordHandle.tryReleaseAudio()
            true
        }
    }

    fun destroy() {
        Log.d(logTag, "destroy service")
        _isReady = false
        _isAudioStart = false

        stopCapture()

        if (reuseVirtualDisplay) {
            virtualDisplay?.release()
            virtualDisplay = null
        }

        releaseMediaProjection()
        mediaProjectionForegroundService = false
        microphoneForegroundService = false
        checkMediaPermission()
        stopForeground(true)
        stopService(Intent(this, FloatingWindowService::class.java))
        stopSelf()
    }

    fun checkMediaPermission(): Boolean {
        Handler(Looper.getMainLooper()).post {
            MainActivity.flutterMethodChannel?.invokeMethod(
                "on_state_changed",
                mapOf("name" to "media", "value" to isReady.toString())
            )
        }
        Handler(Looper.getMainLooper()).post {
            MainActivity.flutterMethodChannel?.invokeMethod(
                "on_state_changed",
                mapOf("name" to "input", "value" to InputService.isOpen.toString())
            )
        }
        return isReady
    }

    private fun startRawVideoRecorder(mp: MediaProjection): Boolean {
        Log.d(logTag, "startRawVideoRecorder,screen info:$SCREEN_INFO")
        val captureSurface = surface
        if (captureSurface == null) {
            Log.d(logTag, "startRawVideoRecorder failed,surface is null")
            return false
        }
        return createOrSetVirtualDisplay(mp, captureSurface)
    }

    private fun startVP9VideoRecorder(mp: MediaProjection): Boolean {
        createMediaCodec()
        val encoder = videoEncoder ?: return false
        val inputSurface = encoder.createInputSurface()
        surface = inputSurface
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            inputSurface.setFrameRate(1F, FRAME_RATE_COMPATIBILITY_DEFAULT)
        }
        encoder.setCallback(cb)
        encoder.start()
        return createOrSetVirtualDisplay(mp, inputSurface)
    }

    // https://github.com/bk138/droidVNC-NG/blob/b79af62db5a1c08ed94e6a91464859ffed6f4e97/app/src/main/java/net/christianbeier/droidvnc_ng/MediaProjectionService.java#L250
    // Reuse virtualDisplay if it exists, to avoid media projection confirmation dialog every connection.
    private fun createOrSetVirtualDisplay(mp: MediaProjection, s: Surface): Boolean {
        return try {
            val existingDisplay = virtualDisplay
            if (existingDisplay != null) {
                existingDisplay.resize(SCREEN_INFO.width, SCREEN_INFO.height, SCREEN_INFO.dpi)
                existingDisplay.setSurface(s)
                true
            } else {
                val display = mp.createVirtualDisplay(
                    "RustDeskVD",
                    SCREEN_INFO.width, SCREEN_INFO.height, SCREEN_INFO.dpi, VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
                    s, null, null
                )
                if (display == null) {
                    Log.e(logTag, "createOrSetVirtualDisplay failed")
                    handleVirtualDisplayFailure()
                } else {
                    virtualDisplay = display
                    true
                }
            }
        } catch (e: SecurityException) {
            Log.w(logTag, "createOrSetVirtualDisplay: got SecurityException", e)
            handleVirtualDisplayFailure()
        }
    }

    private fun handleVirtualDisplayFailure(): Boolean {
        captureRestartPending = true
        virtualDisplay?.release()
        virtualDisplay = null
        releaseMediaProjection()
        setMediaProjectionForegroundService(false)
        _isReady = false
        checkMediaPermission()
        requestMediaProjection(true)
        return false
    }

    private val cb: MediaCodec.Callback = object : MediaCodec.Callback() {
        override fun onInputBufferAvailable(codec: MediaCodec, index: Int) {}
        override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) {}

        override fun onOutputBufferAvailable(
            codec: MediaCodec,
            index: Int,
            info: MediaCodec.BufferInfo
        ) {
            codec.getOutputBuffer(index)?.let { buf ->
                sendVP9Thread.execute {
                    val byteArray = ByteArray(buf.limit())
                    buf.get(byteArray)
                    // sendVp9(byteArray)
                    codec.releaseOutputBuffer(index, false)
                }
            }
        }

        override fun onError(codec: MediaCodec, e: MediaCodec.CodecException) {
            Log.e(logTag, "MediaCodec.Callback error:$e")
        }
    }

    private fun createMediaCodec() {
        Log.d(logTag, "MediaFormat.MIMETYPE_VIDEO_VP9 :$MIME_TYPE")
        videoEncoder = MediaCodec.createEncoderByType(MIME_TYPE)
        val mFormat =
            MediaFormat.createVideoFormat(MIME_TYPE, SCREEN_INFO.width, SCREEN_INFO.height)
        mFormat.setInteger(MediaFormat.KEY_BIT_RATE, VIDEO_KEY_BIT_RATE)
        mFormat.setInteger(MediaFormat.KEY_FRAME_RATE, VIDEO_KEY_FRAME_RATE)
        mFormat.setInteger(
            MediaFormat.KEY_COLOR_FORMAT,
            MediaCodecInfo.CodecCapabilities.COLOR_FormatYUV420Flexible
        )
        mFormat.setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 5)
        try {
            videoEncoder!!.configure(mFormat, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        } catch (e: Exception) {
            Log.e(logTag, "mEncoder.configure fail!")
        }
    }

    private fun initNotification() {
        notificationManager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        notificationChannel = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val channelId = "RustDesk"
            val channelName = "RustDesk Service"
            val channel = NotificationChannel(
                channelId,
                channelName, NotificationManager.IMPORTANCE_HIGH
            ).apply {
                description = "RustDesk Service Channel"
            }
            channel.lightColor = Color.BLUE
            channel.lockscreenVisibility = Notification.VISIBILITY_PRIVATE
            notificationManager.createNotificationChannel(channel)
            channelId
        } else {
            ""
        }
        notificationBuilder = NotificationCompat.Builder(this, notificationChannel)
    }

    @SuppressLint("UnspecifiedImmutableFlag")
    private fun createForegroundNotification() {
        val intent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_RESET_TASK_IF_NEEDED
            action = Intent.ACTION_MAIN
            addCategory(Intent.CATEGORY_LAUNCHER)
            putExtra("type", type)
        }
        val pendingIntent = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            PendingIntent.getActivity(this, 0, intent, FLAG_UPDATE_CURRENT or FLAG_IMMUTABLE)
        } else {
            PendingIntent.getActivity(this, 0, intent, FLAG_UPDATE_CURRENT)
        }
        val notification = notificationBuilder
            .setOngoing(true)
            .setSmallIcon(R.mipmap.ic_stat_logo)
            .setDefaults(Notification.DEFAULT_ALL)
            .setAutoCancel(true)
            .setPriority(NotificationCompat.PRIORITY_DEFAULT)
            .setContentTitle(DEFAULT_NOTIFY_TITLE)
            .setContentText(translate(DEFAULT_NOTIFY_TEXT))
            .setOnlyAlertOnce(true)
            .setContentIntent(pendingIntent)
            .setColor(ContextCompat.getColor(this, R.color.primary))
            .setWhen(System.currentTimeMillis())
            .build()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(DEFAULT_NOTIFY_ID, notification, foregroundServiceType())
        } else {
            startForeground(DEFAULT_NOTIFY_ID, notification)
        }
    }

    @RequiresApi(Build.VERSION_CODES.Q)
    private fun foregroundServiceType(): Int {
        var serviceType = ServiceInfo.FOREGROUND_SERVICE_TYPE_NONE
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            // Keep a valid FGS type while the unattended host is idle and no capture type is active.
            serviceType = serviceType or ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
        }
        if (mediaProjectionForegroundService) {
            serviceType = serviceType or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && microphoneForegroundService) {
            serviceType = serviceType or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
        }
        return serviceType
    }

    private fun setMediaProjectionForegroundService(enabled: Boolean): Boolean {
        return updateForegroundServiceTypes(enabled, microphoneForegroundService)
    }

    private fun setMicrophoneForegroundService(enabled: Boolean): Boolean {
        return updateForegroundServiceTypes(mediaProjectionForegroundService, enabled)
    }

    private fun updateForegroundServiceTypes(
        mediaProjectionEnabled: Boolean,
        microphoneEnabled: Boolean,
    ): Boolean {
        if (mediaProjectionForegroundService == mediaProjectionEnabled &&
            microphoneForegroundService == microphoneEnabled) {
            return true
        }
        val previousMediaProjection = mediaProjectionForegroundService
        val previousMicrophone = microphoneForegroundService
        mediaProjectionForegroundService = mediaProjectionEnabled
        microphoneForegroundService = microphoneEnabled
        return try {
            createForegroundNotification()
            true
        } catch (error: SecurityException) {
            mediaProjectionForegroundService = previousMediaProjection
            microphoneForegroundService = previousMicrophone
            Log.e(logTag, "Failed to update foreground service types", error)
            false
        } catch (error: IllegalStateException) {
            mediaProjectionForegroundService = previousMediaProjection
            microphoneForegroundService = previousMicrophone
            Log.e(logTag, "Failed to update foreground service types", error)
            false
        }
    }

    private fun loginRequestNotification(
        clientID: Int,
        type: String,
        username: String,
        peerId: String
    ) {
        val notification = notificationBuilder
            .setOngoing(false)
            .setPriority(NotificationCompat.PRIORITY_MAX)
            .setContentTitle(translate("Do you accept?"))
            .setContentText("$type:$username-$peerId")
            // .setStyle(MediaStyle().setShowActionsInCompactView(0, 1))
            // .addAction(R.drawable.check_blue, "check", genLoginRequestPendingIntent(true))
            // .addAction(R.drawable.close_red, "close", genLoginRequestPendingIntent(false))
            .build()
        notificationManager.notify(getClientNotifyID(clientID), notification)
    }

    private fun onClientAuthorizedNotification(
        clientID: Int,
        type: String,
        username: String,
        peerId: String
    ) {
        cancelNotification(clientID)
        val notification = notificationBuilder
            .setOngoing(false)
            .setPriority(NotificationCompat.PRIORITY_MAX)
            .setContentTitle("$type ${translate("Established")}")
            .setContentText("$username - $peerId")
            .build()
        notificationManager.notify(getClientNotifyID(clientID), notification)
    }

    private fun voiceCallRequestNotification(
        clientID: Int,
        type: String,
        username: String,
        peerId: String
    ) {
        val notification = notificationBuilder
            .setOngoing(false)
            .setPriority(NotificationCompat.PRIORITY_MAX)
            .setContentTitle(translate("Do you accept?"))
            .setContentText("$type:$username-$peerId")
            .build()
        notificationManager.notify(getClientNotifyID(clientID), notification)
    }

    private fun getClientNotifyID(clientID: Int): Int {
        return clientID + NOTIFY_ID_OFFSET
    }

    fun cancelNotification(clientID: Int) {
        notificationManager.cancel(getClientNotifyID(clientID))
    }

    @SuppressLint("UnspecifiedImmutableFlag")
    private fun genLoginRequestPendingIntent(res: Boolean): PendingIntent {
        val intent = Intent(this, MainService::class.java).apply {
            action = ACT_LOGIN_REQ_NOTIFY
            putExtra(EXT_LOGIN_REQ_NOTIFY, res)
        }
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            PendingIntent.getService(this, 111, intent, FLAG_IMMUTABLE)
        } else {
            PendingIntent.getService(this, 111, intent, FLAG_UPDATE_CURRENT)
        }
    }

    private fun setTextNotification(_title: String?, _text: String?) {
        val title = _title ?: DEFAULT_NOTIFY_TITLE
        val text = _text ?: translate(DEFAULT_NOTIFY_TEXT)
        val notification = notificationBuilder
            .clearActions()
            .setStyle(null)
            .setContentTitle(title)
            .setContentText(text)
            .build()
        notificationManager.notify(DEFAULT_NOTIFY_ID, notification)
    }
}
