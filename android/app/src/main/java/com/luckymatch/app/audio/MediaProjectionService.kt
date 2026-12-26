package com.luckymatch.app.audio

import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat

class MediaProjectionService : Service() {

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        synchronized(sessionLock) {
            activeService = this
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        synchronized(sessionLock) {
            activeService = this
        }
        when (intent?.action) {
            ACTION_START -> handleStartProjection(intent)
            ACTION_STOP -> {
                val hadActive = releaseProjectionInternal()
                if (hadActive) {
                    onProjectionStopped?.invoke()
                }
                stopForegroundAndSelf()
            }
        }
        return START_NOT_STICKY
    }

    private fun handleStartProjection(intent: Intent) {
        ensureNotificationChannel()
        val notification = buildNotification()

        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                var fgsTypes = ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
                if (ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO)
                    == PackageManager.PERMISSION_GRANTED
                ) {
                    fgsTypes = fgsTypes or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
                }
                startForeground(NOTIFICATION_ID, notification, fgsTypes)
            } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(
                    NOTIFICATION_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION,
                )
            } else {
                startForeground(NOTIFICATION_ID, notification)
            }
        } catch (t: Throwable) {
            Log.e(TAG, "Failed to start foreground service for MediaProjection", t)
            stopSelf()
            notifyReady(false, t.message ?: "Failed to start internal audio service")
            return
        }

        val resultCode = intent.getIntExtra(EXTRA_RESULT_CODE, 0)
        val resultData: Intent? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            intent.getParcelableExtra(EXTRA_RESULT_DATA, Intent::class.java)
        } else {
            @Suppress("DEPRECATION")
            intent.getParcelableExtra(EXTRA_RESULT_DATA)
        }

        if (resultCode != Activity.RESULT_OK || resultData == null) {
            Log.w(TAG, "Invalid MediaProjection result (resultCode=$resultCode, hasData=${resultData != null})")
            stopForegroundAndSelf()
            notifyReady(false, "Internal audio permission was cancelled")
            return
        }

        releaseProjectionInternal()

        val projection = try {
            val mgr = getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
            mgr.getMediaProjection(resultCode, resultData)
        } catch (t: Throwable) {
            Log.e(TAG, "getMediaProjection failed", t)
            stopForegroundAndSelf()
            notifyReady(false, t.message ?: "Failed to acquire MediaProjection")
            return
        }

        if (projection == null) {
            Log.e(TAG, "getMediaProjection returned null")
            stopForegroundAndSelf()
            notifyReady(false, "Failed to acquire MediaProjection")
            return
        }

        val callback = object : MediaProjection.Callback() {
            override fun onStop() {
                var stoppedActive = false
                synchronized(sessionLock) {
                    if (activeProjection === projection) {
                        stoppedActive = true
                        activeProjection = null
                        activeCallback = null
                    }
                }
                if (stoppedActive) {
                    Log.i(TAG, "MediaProjection stopped by system/user")
                    onProjectionStopped?.invoke()
                    stopForegroundAndSelf()
                }
            }
        }

        projection.registerCallback(callback, Handler(Looper.getMainLooper()))

        synchronized(sessionLock) {
            activeProjection = projection
            activeCallback = callback
            activeService = this
        }

        notifyReady(true, null)
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        Log.i(TAG, "Task removed; tearing down MediaProjection session")
        val hadActive = releaseProjectionInternal()
        if (hadActive) {
            onProjectionStopped?.invoke()
        }
        stopForegroundAndSelf()
        super.onTaskRemoved(rootIntent)
    }

    override fun onDestroy() {
        synchronized(sessionLock) {
            if (activeService === this) {
                activeService = null
            }
        }
        releaseProjectionInternal()
        runCatching { stopForeground(STOP_FOREGROUND_REMOVE) }
        super.onDestroy()
    }

    private fun stopForegroundAndSelf() {
        runCatching { stopForeground(STOP_FOREGROUND_REMOVE) }
        stopSelf()
    }

    private fun ensureNotificationChannel() {
        val mgr = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        val channel = NotificationChannel(
            CHANNEL_ID,
            "Internal Audio Capture",
            NotificationManager.IMPORTANCE_LOW,
        ).apply {
            description = "Active while LuckyMatch captures device audio for song recognition"
        }
        mgr.createNotificationChannel(channel)
    }

    private fun buildNotification(): Notification {
        val stopIntent = Intent(this, MediaProjectionService::class.java).apply {
            action = ACTION_STOP
        }
        val stopPendingIntent = PendingIntent.getService(
            this,
            STOP_REQUEST_CODE,
            stopIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setContentTitle("LuckyMatch")
            .setContentText("Capturing device audio for song recognition")
            .setSmallIcon(android.R.drawable.ic_btn_speak_now)
            .addAction(
                android.R.drawable.ic_menu_close_clear_cancel,
                "Stop",
                stopPendingIntent,
            )
            .setOngoing(true)
            .setSilent(true)
            .build()
    }

    companion object {
        private const val TAG = "LuckyMatchProjection"
        private const val CHANNEL_ID = "luckymatch_capture"
        private const val NOTIFICATION_ID = 1001
        private const val STOP_REQUEST_CODE = 1002
        const val ACTION_START = "com.luckymatch.app.action.START_PROJECTION"
        const val ACTION_STOP = "com.luckymatch.app.action.STOP_PROJECTION"
        const val EXTRA_RESULT_CODE = "extra_result_code"
        const val EXTRA_RESULT_DATA = "extra_result_data"

        private val sessionLock = Any()
        private val mainHandler = Handler(Looper.getMainLooper())

        @Volatile
        var activeProjection: MediaProjection? = null
            private set

        val isProjectionActive: Boolean
            get() = activeProjection != null

        private var activeCallback: MediaProjection.Callback? = null
        private var activeService: MediaProjectionService? = null

        @Volatile
        var onProjectionReady: ((Boolean, String?) -> Unit)? = null

        @Volatile
        var onProjectionStopped: (() -> Unit)? = null

        private fun notifyReady(ready: Boolean, error: String?) {
            val cb = synchronized(sessionLock) {
                val pending = onProjectionReady
                onProjectionReady = null
                pending
            }
            cb?.invoke(ready, error)
        }

        private fun releaseProjectionInternal(): Boolean {
            val proj: MediaProjection?
            val cb: MediaProjection.Callback?
            synchronized(sessionLock) {
                proj = activeProjection
                cb = activeCallback
                activeProjection = null
                activeCallback = null
            }
            if (proj != null && cb != null) {
                runCatching { proj.unregisterCallback(cb) }
            }
            if (proj != null) {
                runCatching { proj.stop() }
                return true
            }
            return false
        }

        fun releaseProjection() {
            synchronized(sessionLock) {
                onProjectionReady = null
            }
            releaseProjectionInternal()
        }

        /**
         * Immediately releases the active MediaProjection and removes the foreground service
         * and notification without calling startService() from background.
         */
        fun stopProjection(context: Context) {
            releaseProjection()
            val svc = synchronized(sessionLock) { activeService }
            if (svc != null) {
                mainHandler.post {
                    runCatching { svc.stopForeground(STOP_FOREGROUND_REMOVE) }
                    runCatching { svc.stopSelf() }
                }
            }
            val appCtx = context.applicationContext
            runCatching {
                appCtx.stopService(Intent(appCtx, MediaProjectionService::class.java))
            }
        }
    }
}
