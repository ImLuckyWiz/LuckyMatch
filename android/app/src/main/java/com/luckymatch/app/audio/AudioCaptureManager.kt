package com.luckymatch.app.audio

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioPlaybackCaptureConfiguration
import android.media.AudioRecord
import android.media.MediaRecorder
import android.media.projection.MediaProjection
import android.os.Build
import android.os.Process
import android.os.SystemClock
import android.util.Log
import androidx.annotation.RequiresApi
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.cos
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlin.math.sqrt

enum class CaptureSource(val label: String) {
    MIC("Microphone"),
    INTERNAL_AUDIO("Internal Audio"),
}

data class CapturedAudio(
    val samples: List<Short>,
    val sampleRate: Int,
    val channels: Int,
    val captureStartElapsedMs: Long,
    val rms: Float,
)

enum class ProgressiveOutcome {
    MATCHED,
    SILENT,
    NO_MATCH,
    CANCELLED,
}

internal data class BuiltAudioRecord(
    val record: AudioRecord,
    val sampleRate: Int,
    val channels: Int,
)

internal class PcmTo16kMonoConverter(
    private val inputSampleRate: Int,
    private val inputChannels: Int,
    private val outputSampleRate: Int = 16_000,
) {
    private var pendingChannelSum: Long = 0L
    private var pendingChannelCount: Int = 0

    // Low-pass Hamming-windowed sinc FIR anti-aliasing filter for downsampling.
    private val useLowPassFir: Boolean = inputSampleRate > outputSampleRate
    private val taps: DoubleArray = if (useLowPassFir) {
        buildLowPassTaps(inputSampleRate, outputSampleRate)
    } else {
        DoubleArray(0)
    }
    private val history: DoubleArray = if (useLowPassFir) DoubleArray(NUM_TAPS) else DoubleArray(0)
    private var histPos: Int = 0

    private val decimFactor: Int =
        if (inputSampleRate > outputSampleRate && inputSampleRate % outputSampleRate == 0) {
            inputSampleRate / outputSampleRate
        } else {
            0
        }
    private var decimCount: Int = 0

    private val ratio: Double = inputSampleRate.toDouble() / outputSampleRate.toDouble()
    private var hasPrev: Boolean = false
    private var prevFiltered: Double = 0.0
    private var nextOffsetFromPrev: Double = 0.0

    init {
        require(inputSampleRate > 0) { "inputSampleRate must be positive" }
        require(inputChannels > 0) { "inputChannels must be positive" }
        require(outputSampleRate > 0) { "outputSampleRate must be positive" }
    }

    fun maxOutputSize(inputCount: Int): Int {
        if (inputCount <= 0) return 1
        val totalFrames = (inputCount + pendingChannelCount) / inputChannels + 1
        return maxOf(
            1,
            ceil(totalFrames.toDouble() * outputSampleRate.toDouble() / inputSampleRate.toDouble()).toInt() + 4,
        )
    }

    fun process(input: ShortArray, count: Int, out: ShortArray): Int {
        val safeCount = count.coerceAtMost(input.size)
        if (safeCount <= 0) return 0

        if (inputSampleRate == outputSampleRate && inputChannels == 1) {
            input.copyInto(out, destinationOffset = 0, startIndex = 0, endIndex = safeCount)
            return safeCount
        }

        var written = 0
        if (inputChannels == 1) {
            for (i in 0 until safeCount) {
                written = pushMonoFrame(input[i].toDouble(), out, written)
            }
        } else {
            for (i in 0 until safeCount) {
                pendingChannelSum += input[i].toLong()
                pendingChannelCount += 1
                if (pendingChannelCount == inputChannels) {
                    val mono = pendingChannelSum.toDouble() / inputChannels.toDouble()
                    pendingChannelSum = 0L
                    pendingChannelCount = 0
                    written = pushMonoFrame(mono, out, written)
                }
            }
        }
        return written
    }

    private fun applyLowPassFir(sample: Double): Double {
        history[histPos] = sample
        var acc = 0.0
        var idx = histPos
        for (k in 0 until NUM_TAPS) {
            acc += taps[k] * history[idx]
            idx -= 1
            if (idx < 0) idx = NUM_TAPS - 1
        }
        histPos += 1
        if (histPos == NUM_TAPS) histPos = 0
        return acc
    }

    private fun pushMonoFrame(mono: Double, out: ShortArray, startIdx: Int): Int {
        var idx = startIdx
        when {
            inputSampleRate == outputSampleRate -> {
                out[idx++] = mono.roundToInt().coerceIn(-32768, 32767).toShort()
            }
            decimFactor > 0 -> {
                val filtered = applyLowPassFir(mono)
                decimCount += 1
                if (decimCount == decimFactor) {
                    out[idx++] = filtered.roundToInt().coerceIn(-32768, 32767).toShort()
                    decimCount = 0
                }
            }
            inputSampleRate > outputSampleRate -> {
                val filtered = applyLowPassFir(mono)
                if (!hasPrev) {
                    out[idx++] = filtered.roundToInt().coerceIn(-32768, 32767).toShort()
                    prevFiltered = filtered
                    hasPrev = true
                    nextOffsetFromPrev = ratio
                } else {
                    while (nextOffsetFromPrev <= 1.0 + 1e-9) {
                        val t = nextOffsetFromPrev.coerceIn(0.0, 1.0)
                        val interp = prevFiltered * (1.0 - t) + filtered * t
                        out[idx++] = interp.roundToInt().coerceIn(-32768, 32767).toShort()
                        nextOffsetFromPrev += ratio
                    }
                    prevFiltered = filtered
                    nextOffsetFromPrev -= 1.0
                }
            }
            else -> {
                if (!hasPrev) {
                    prevFiltered = mono
                    hasPrev = true
                    out[idx++] = mono.roundToInt().coerceIn(-32768, 32767).toShort()
                    nextOffsetFromPrev = ratio
                } else {
                    while (nextOffsetFromPrev <= 1.0 + 1e-9) {
                        val t = nextOffsetFromPrev.coerceIn(0.0, 1.0)
                        val interp = prevFiltered * (1.0 - t) + mono * t
                        out[idx++] = interp.roundToInt().coerceIn(-32768, 32767).toShort()
                        nextOffsetFromPrev += ratio
                    }
                    nextOffsetFromPrev -= 1.0
                    prevFiltered = mono
                }
            }
        }
        return idx
    }

    companion object {
        internal const val NUM_TAPS = 31
        private const val HALF = NUM_TAPS / 2

        private fun buildLowPassTaps(inputSampleRate: Int, outputSampleRate: Int): DoubleArray {
            // Cutoff at 0.42 * outputSampleRate (6,720 Hz for 16 kHz output) to suppress aliasing
            // into Shazam's 250-5,500 Hz fingerprinting bands while keeping passband flat.
            val fc = (0.42 * outputSampleRate.toDouble()) / inputSampleRate.toDouble()
            val coeffs = DoubleArray(NUM_TAPS)
            var sum = 0.0
            for (k in 0 until NUM_TAPS) {
                val m = k - HALF
                val sinc = if (m == 0) {
                    2.0 * fc
                } else {
                    sin(2.0 * PI * fc * m.toDouble()) / (PI * m.toDouble())
                }
                val window = 0.54 - 0.46 * cos(2.0 * PI * k.toDouble() / (NUM_TAPS - 1).toDouble())
                val v = sinc * window
                coeffs[k] = v
                sum += v
            }
            if (sum != 0.0) {
                for (k in 0 until NUM_TAPS) {
                    coeffs[k] /= sum
                }
            }
            return coeffs
        }
    }
}

object AudioCaptureManager {
    private const val TAG = "LuckyMatchAudio"
    private const val TARGET_SAMPLE_RATE = 16_000
    private val PROGRESSIVE_CHECKPOINTS = floatArrayOf(3.5f, 7.0f, 11.5f)
    private const val PROGRESSIVE_SLIDE_STEP_SECONDS = 4.5f

    private const val NORMALIZE_THRESHOLD = 8_000
    private const val NORMALIZE_TARGET_PEAK = 16_000.0
    private const val NORMALIZE_MAX_GAIN = 12.0

    private data class CaptureCandidate(
        val sampleRate: Int,
        val channelMask: Int,
        val channels: Int,
    )

    private data class CaptureHandle(
        val record: AudioRecord,
        val sampleRate: Int,
        val channels: Int,
    )

    internal fun normalizeForRecognition(samples: List<Short>): List<Short> {
        var maxAbs = 0
        for (s in samples) {
            val a = abs(s.toInt())
            if (a > maxAbs) maxAbs = a
        }
        if (maxAbs == 0 || maxAbs >= NORMALIZE_THRESHOLD) {
            return samples
        }
        val gain = minOf(NORMALIZE_TARGET_PEAK / maxAbs.toDouble(), NORMALIZE_MAX_GAIN)
        return samples.map { (it.toDouble() * gain).roundToInt().coerceIn(-32768, 32767).toShort() }
    }

    private fun buildInternalAudioCandidates(context: Context): List<CaptureCandidate> {
        val nativeRate = runCatching {
            val mgr = context.getSystemService(Context.AUDIO_SERVICE) as? AudioManager
            mgr?.getProperty(AudioManager.PROPERTY_OUTPUT_SAMPLE_RATE)?.toIntOrNull()
        }.getOrNull()?.takeIf { it in 16_000..96_000 }

        val list = ArrayList<CaptureCandidate>(8)
        val seen = HashSet<CaptureCandidate>()
        fun add(sampleRate: Int, channelMask: Int, channels: Int) {
            val c = CaptureCandidate(sampleRate, channelMask, channels)
            if (seen.add(c)) list.add(c)
        }

        if (nativeRate != null) add(nativeRate, AudioFormat.CHANNEL_IN_STEREO, 2)
        add(48_000, AudioFormat.CHANNEL_IN_STEREO, 2)
        add(44_100, AudioFormat.CHANNEL_IN_STEREO, 2)
        if (nativeRate != null) add(nativeRate, AudioFormat.CHANNEL_IN_MONO, 1)
        add(48_000, AudioFormat.CHANNEL_IN_MONO, 1)
        add(44_100, AudioFormat.CHANNEL_IN_MONO, 1)
        add(16_000, AudioFormat.CHANNEL_IN_MONO, 1)
        return list
    }

    @RequiresApi(Build.VERSION_CODES.Q)
    @SuppressLint("MissingPermission")
    internal fun createInternalAudioRecord(
        context: Context,
        projection: MediaProjection,
    ): BuiltAudioRecord {
        var lastError: String? = null
        val candidates = buildInternalAudioCandidates(context)

        for (candidate in candidates) {
            val minBuf = AudioRecord.getMinBufferSize(
                candidate.sampleRate,
                candidate.channelMask,
                AudioFormat.ENCODING_PCM_16BIT,
            )
            if (minBuf <= 0) {
                lastError = "getMinBufferSize failed ($minBuf) for ${candidate.sampleRate}Hz/${candidate.channels}ch"
                Log.w(TAG, lastError)
                continue
            }

            val bufBytes = maxOf(minBuf * 2, candidate.sampleRate * candidate.channels * 2 / 5)
            val format = AudioFormat.Builder()
                .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setSampleRate(candidate.sampleRate)
                .setChannelMask(candidate.channelMask)
                .build()

            val config = AudioPlaybackCaptureConfiguration.Builder(projection)
                .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
                .addMatchingUsage(AudioAttributes.USAGE_GAME)
                .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN)
                .excludeUid(Process.myUid())
                .build()

            val record = try {
                AudioRecord.Builder()
                    .setAudioFormat(format)
                    .setBufferSizeInBytes(bufBytes)
                    .setAudioPlaybackCaptureConfig(config)
                    .build()
            } catch (t: Throwable) {
                lastError = "${candidate.sampleRate}Hz/${candidate.channels}ch build failed: ${t.message ?: t::class.java.simpleName}"
                Log.w(TAG, lastError, t)
                continue
            }

            if (record.state == AudioRecord.STATE_INITIALIZED) {
                Log.i(
                    TAG,
                    "Initialized Internal Audio AudioRecord (${candidate.sampleRate}Hz, ${candidate.channels}ch, buf=${bufBytes}B)",
                )
                return BuiltAudioRecord(
                    record = record,
                    sampleRate = candidate.sampleRate,
                    channels = candidate.channels,
                )
            } else {
                lastError = "AudioRecord state=${record.state} for ${candidate.sampleRate}Hz/${candidate.channels}ch"
                Log.w(TAG, lastError)
                runCatching { record.release() }
            }
        }

        throw IllegalStateException("AudioRecord failed to initialize for Internal Audio (${lastError ?: "unknown error"})")
    }

    @SuppressLint("MissingPermission")
    private fun buildMicAudioRecord(): BuiltAudioRecord {
        val minBufBytes = AudioRecord.getMinBufferSize(
            TARGET_SAMPLE_RATE,
            AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT,
        ).coerceAtLeast(4096)

        val format = AudioFormat.Builder()
            .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
            .setSampleRate(TARGET_SAMPLE_RATE)
            .setChannelMask(AudioFormat.CHANNEL_IN_MONO)
            .build()

        val record = AudioRecord.Builder()
            .setAudioSource(MediaRecorder.AudioSource.MIC)
            .setAudioFormat(format)
            .setBufferSizeInBytes(minBufBytes * 2)
            .build()

        if (record.state != AudioRecord.STATE_INITIALIZED) {
            record.release()
            throw IllegalStateException("AudioRecord failed to initialize for Microphone")
        }
        return BuiltAudioRecord(record = record, sampleRate = TARGET_SAMPLE_RATE, channels = 1)
    }

    private fun acquireAndStartCapture(context: Context, source: CaptureSource): CaptureHandle {
        return when (source) {
            CaptureSource.MIC -> {
                val built = buildMicAudioRecord()
                try {
                    built.record.startRecording()
                    if (built.record.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
                        throw IllegalStateException("Microphone AudioRecord failed to enter recording state")
                    }
                } catch (t: Throwable) {
                    runCatching { built.record.release() }
                    throw t
                }
                Log.i(TAG, "Started Microphone capture (${built.sampleRate}Hz, ${built.channels}ch)")
                CaptureHandle(built.record, built.sampleRate, built.channels)
            }
            CaptureSource.INTERNAL_AUDIO -> {
                if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
                    throw IllegalStateException("Internal audio capture requires Android 10 or newer")
                }
                val projection = MediaProjectionService.activeProjection
                    ?: throw IllegalStateException("Internal audio permission has not been granted yet")

                var created: BuiltAudioRecord? = null
                try {
                    val built = createInternalAudioRecord(context, projection)
                    created = built
                    built.record.startRecording()
                    if (built.record.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
                        throw IllegalStateException(
                            "Internal AudioRecord did not enter recording state (${built.record.recordingState})",
                        )
                    }
                    Log.i(TAG, "Started Internal Audio capture (${built.sampleRate}Hz, ${built.channels}ch)")
                    CaptureHandle(built.record, built.sampleRate, built.channels)
                } catch (t: Throwable) {
                    created?.record?.let { rec ->
                        runCatching { rec.stop() }
                        runCatching { rec.release() }
                    }
                    MediaProjectionService.stopProjection(context)
                    throw t
                }
            }
        }
    }

    private fun teardownCapture(context: Context, source: CaptureSource, handle: CaptureHandle) {
        runCatching { handle.record.stop() }
        runCatching { handle.record.release() }
        if (source == CaptureSource.INTERNAL_AUDIO) {
            MediaProjectionService.stopProjection(context)
        }
    }

    suspend fun captureClip(
        context: Context,
        source: CaptureSource,
        seconds: Float = 10.5f,
        onAudioLevel: (Float) -> Unit = {},
    ): CapturedAudio? {
        val appContext = context.applicationContext
        val clampedSeconds = seconds.coerceIn(2.0f, 12.0f)
        val totalSamplesTarget = (TARGET_SAMPLE_RATE * clampedSeconds).toInt()
        val handle = acquireAndStartCapture(appContext, source)
        val record = handle.record
        val converter = PcmTo16kMonoConverter(handle.sampleRate, handle.channels, TARGET_SAMPLE_RATE)

        val framesPerRead = ((handle.sampleRate * 64) / 1000).coerceAtLeast(512)
        val chunk = ShortArray(framesPerRead * handle.channels)
        val monoOut = ShortArray(converter.maxOutputSize(chunk.size))
        val collected = ArrayList<Short>(totalSamplesTarget + 2048)

        var captureStartMs: Long? = null
        var smoothedLevel = 0f
        val deadlineMs = SystemClock.elapsedRealtime() + ((clampedSeconds + 5.0f) * 1000L).toLong()

        try {
            while (collected.size < totalSamplesTarget) {
                if (!currentCoroutineContext().isActive) {
                    return null
                }
                if (source == CaptureSource.INTERNAL_AUDIO && !MediaProjectionService.isProjectionActive) {
                    Log.w(TAG, "Internal audio projection stopped during clip capture")
                    return null
                }
                if (SystemClock.elapsedRealtime() > deadlineMs) {
                    if (collected.isEmpty()) return null
                    break
                }

                val readCount = record.read(chunk, 0, chunk.size, AudioRecord.READ_BLOCKING)
                if (readCount > 0) {
                    val convertedCount = converter.process(chunk, readCount, monoOut)
                    if (convertedCount > 0) {
                        if (captureStartMs == null) {
                            captureStartMs = SystemClock.elapsedRealtime() -
                                ((convertedCount * 1000L) / TARGET_SAMPLE_RATE.toLong())
                        }
                        val remaining = totalSamplesTarget - collected.size
                        val toTake = convertedCount.coerceAtMost(remaining)
                        for (i in 0 until toTake) {
                            collected.add(monoOut[i])
                        }
                        if (toTake > 0) {
                            smoothedLevel = updateSmoothedLevel(monoOut, toTake, smoothedLevel)
                            onAudioLevel(smoothedLevel)
                        }
                    }
                } else if (readCount == 0) {
                    if (record.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
                        Log.w(TAG, "AudioRecord stopped recording during clip capture")
                        break
                    }
                } else {
                    throw IllegalStateException("AudioRecord read failed ($readCount)")
                }
            }
        } finally {
            onAudioLevel(0f)
            teardownCapture(appContext, source, handle)
        }

        val anchor = captureStartMs ?: SystemClock.elapsedRealtime()
        val rms = computeRms(collected)
        if (rms < 0.0005f) {
            Log.w(TAG, "captureClip(${source.label}) finished with near-silent RMS=$rms (samples=${collected.size})")
        }
        val samplesOut = if (rms >= 0.0005f) normalizeForRecognition(collected) else collected
        return CapturedAudio(
            samples = samplesOut,
            sampleRate = TARGET_SAMPLE_RATE,
            channels = 1,
            captureStartElapsedMs = anchor,
            rms = rms,
        )
    }

    /**
     * Continuously captures into a bounded rolling window ([maxWindowSeconds], max 12s) while
     * calling [onTryMatch] at growing checkpoints (3.5s, 7.0s, 11.5s) and then sliding the
     * rolling window forward every 4.5s until a match succeeds or [maxTotalSeconds] elapses.
     *
     * For [CaptureSource.INTERNAL_AUDIO], tears down both [AudioRecord] and the active
     * [MediaProjection] foreground service immediately when capture finishes or is cancelled.
     */
    suspend fun captureProgressive(
        context: Context,
        source: CaptureSource,
        silenceRmsThreshold: Float = 0.0005f,
        maxWindowSeconds: Float = 12.0f,
        maxTotalSeconds: Float = 45.0f,
        silenceTimeoutSeconds: Float? = null,
        onAudioLevel: (Float) -> Unit = {},
        onTryMatch: suspend (CapturedAudio) -> Boolean,
    ): ProgressiveOutcome {
        val appContext = context.applicationContext
        val clampedWindow = maxWindowSeconds.coerceIn(2.0f, 12.0f)
        val maxSamples = (TARGET_SAMPLE_RATE * clampedWindow).toInt()
        val handle = acquireAndStartCapture(appContext, source)
        val record = handle.record
        val converter = PcmTo16kMonoConverter(handle.sampleRate, handle.channels, TARGET_SAMPLE_RATE)

        val lock = Any()
        val rolling = ArrayDeque<Short>(maxSamples + 2048)
        var firstSampleElapsedMs: Long? = null
        var droppedSamples = 0L
        var totalReceivedSamples = 0L
        var readerError: Throwable? = null
        val stopRequested = AtomicBoolean(false)
        val hadAudioActivity = AtomicBoolean(false)
        val startedAtMs = SystemClock.elapsedRealtime()

        return coroutineScope {
            var readerJob: kotlinx.coroutines.Job? = null
            try {
                readerJob = launch(Dispatchers.IO) {
                    val framesPerRead = ((handle.sampleRate * 64) / 1000).coerceAtLeast(512)
                    val chunk = ShortArray(framesPerRead * handle.channels)
                    val monoOut = ShortArray(converter.maxOutputSize(chunk.size))
                    var smoothedLevel = 0f

                    while (isActive && !stopRequested.get()) {
                        if (source == CaptureSource.INTERNAL_AUDIO && !MediaProjectionService.isProjectionActive) {
                            Log.w(TAG, "Internal audio projection stopped during progressive capture")
                            break
                        }

                        val readCount = record.read(chunk, 0, chunk.size, AudioRecord.READ_BLOCKING)
                        if (readCount > 0) {
                            val convertedCount = converter.process(chunk, readCount, monoOut)
                            if (convertedCount > 0) {
                                val nowMs = SystemClock.elapsedRealtime()
                                synchronized(lock) {
                                    if (firstSampleElapsedMs == null) {
                                        firstSampleElapsedMs = nowMs -
                                            ((convertedCount * 1000L) / TARGET_SAMPLE_RATE.toLong())
                                    }
                                    for (i in 0 until convertedCount) {
                                        rolling.addLast(monoOut[i])
                                    }
                                    totalReceivedSamples += convertedCount.toLong()
                                    while (rolling.size > maxSamples) {
                                        rolling.removeFirst()
                                        droppedSamples += 1L
                                    }
                                }
                                smoothedLevel = updateSmoothedLevel(monoOut, convertedCount, smoothedLevel)
                                if (smoothedLevel >= 0.003f) {
                                    hadAudioActivity.set(true)
                                }
                                onAudioLevel(smoothedLevel)
                            }
                        } else if (readCount == 0) {
                            if (record.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
                                Log.w(TAG, "AudioRecord stopped recording during progressive capture")
                                break
                            }
                        } else if (!stopRequested.get()) {
                            synchronized(lock) {
                                readerError = IllegalStateException("AudioRecord read failed ($readCount)")
                            }
                            break
                        }
                    }
                }

                val deadlineMs = startedAtMs + ((maxTotalSeconds + 3.0f) * 1000L).toLong()
                var checkpointIdx = 0
                var nextCheckSec = PROGRESSIVE_CHECKPOINTS[0]
                var hadNonSilent = false

                while (isActive) {
                    if (source == CaptureSource.INTERNAL_AUDIO && !MediaProjectionService.isProjectionActive) {
                        return@coroutineScope ProgressiveOutcome.CANCELLED
                    }

                    val err = synchronized(lock) { readerError }
                    if (err != null) {
                        throw err
                    }

                    val nowLoopMs = SystemClock.elapsedRealtime()
                    if (silenceTimeoutSeconds != null &&
                        !hadAudioActivity.get() &&
                        (nowLoopMs - startedAtMs) >= (silenceTimeoutSeconds * 1000f).toLong()
                    ) {
                        Log.w(TAG, "captureProgressive(${source.label}) timed out waiting for non-silent audio")
                        return@coroutineScope ProgressiveOutcome.SILENT
                    }

                    if (nextCheckSec > maxTotalSeconds || nowLoopMs > deadlineMs) {
                        if (!hadNonSilent) {
                            Log.w(TAG, "captureProgressive(${source.label}) ended with only silent audio")
                        }
                        return@coroutineScope if (hadNonSilent) {
                            ProgressiveOutcome.NO_MATCH
                        } else {
                            ProgressiveOutcome.SILENT
                        }
                    }

                    val receivedSecs = synchronized(lock) {
                        totalReceivedSamples.toFloat() / TARGET_SAMPLE_RATE.toFloat()
                    }

                    if (receivedSecs >= nextCheckSec) {
                        checkpointIdx += 1
                        nextCheckSec = if (checkpointIdx < PROGRESSIVE_CHECKPOINTS.size) {
                            PROGRESSIVE_CHECKPOINTS[checkpointIdx]
                        } else {
                            nextCheckSec + PROGRESSIVE_SLIDE_STEP_SECONDS
                        }

                        val snapshot = synchronized(lock) {
                            val firstAt = firstSampleElapsedMs
                            if (firstAt == null || rolling.isEmpty()) {
                                null
                            } else {
                                val rawList = rolling.toList()
                                val rawRms = computeRms(rawList)
                                val anchorMs = firstAt + ((droppedSamples * 1000L) / TARGET_SAMPLE_RATE.toLong())
                                CapturedAudio(
                                    samples = rawList,
                                    sampleRate = TARGET_SAMPLE_RATE,
                                    channels = 1,
                                    captureStartElapsedMs = anchorMs,
                                    rms = rawRms,
                                )
                            }
                        }

                        if (snapshot != null && snapshot.rms >= silenceRmsThreshold) {
                            hadAudioActivity.set(true)
                            hadNonSilent = true
                            val normalized = snapshot.copy(
                                samples = normalizeForRecognition(snapshot.samples),
                            )
                            if (onTryMatch(normalized)) {
                                return@coroutineScope ProgressiveOutcome.MATCHED
                            }
                        }
                    }

                    delay(80L)
                }

                ProgressiveOutcome.CANCELLED
            } finally {
                stopRequested.set(true)
                runCatching { record.stop() }
                withContext(NonCancellable) {
                    readerJob?.cancel()
                    runCatching { readerJob?.join() }
                    teardownCapture(appContext, source, handle)
                }
                onAudioLevel(0f)
            }
        }
    }

    private fun updateSmoothedLevel(chunk: ShortArray, count: Int, current: Float): Float {
        if (count <= 0) return current
        var sumSq = 0.0
        for (i in 0 until count) {
            val norm = chunk[i].toDouble() / 32768.0
            sumSq += norm * norm
        }
        val chunkRms = sqrt(sumSq / count.toDouble()).toFloat()
        val target = (chunkRms * 6.5f).coerceIn(0f, 1f)
        val coeff = if (target > current) 0.65f else 0.22f
        return current + (target - current) * coeff
    }

    private fun computeRms(samples: List<Short>): Float {
        if (samples.isEmpty()) return 0f
        var sumSq = 0.0
        for (s in samples) {
            val norm = s.toDouble() / 32768.0
            sumSq += norm * norm
        }
        return sqrt(sumSq / samples.size.toDouble()).toFloat()
    }
}
