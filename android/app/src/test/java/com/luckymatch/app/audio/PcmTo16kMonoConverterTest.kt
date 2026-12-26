package com.luckymatch.app.audio

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlin.math.sqrt

class PcmTo16kMonoConverterTest {

    private fun computeRms(samples: ShortArray, startIndex: Int = 0): Double {
        val count = samples.size - startIndex
        if (count <= 0) return 0.0
        var sumSq = 0.0
        for (i in startIndex until samples.size) {
            val norm = samples[i].toDouble() / 32768.0
            sumSq += norm * norm
        }
        return sqrt(sumSq / count.toDouble())
    }

    private fun convertContiguous(
        sampleRate: Int,
        channels: Int,
        input: ShortArray,
    ): ShortArray {
        val converter = PcmTo16kMonoConverter(sampleRate, channels, 16_000)
        val out = ShortArray(converter.maxOutputSize(input.size))
        val count = converter.process(input, input.size, out)
        return out.copyOf(count)
    }

    private fun convertStreaming(
        sampleRate: Int,
        channels: Int,
        input: ShortArray,
        chunkSizes: IntArray,
    ): ShortArray {
        val converter = PcmTo16kMonoConverter(sampleRate, channels, 16_000)
        val collected = ArrayList<Short>()
        var offset = 0
        var chunkIdx = 0
        while (offset < input.size) {
            val size = chunkSizes[chunkIdx % chunkSizes.size].coerceAtMost(input.size - offset)
            val slice = input.copyOfRange(offset, offset + size)
            val out = ShortArray(converter.maxOutputSize(size))
            val written = converter.process(slice, size, out)
            for (i in 0 until written) {
                collected.add(out[i])
            }
            offset += size
            chunkIdx += 1
        }
        return collected.toShortArray()
    }

    @Test
    fun downsamples48kStereoSineTo16kMono() {
        val sr = 48_000
        val frames = sr // 1 second
        val input = ShortArray(frames * 2)
        for (i in 0 until frames) {
            val t = i.toDouble() / sr.toDouble()
            val v = (sin(2.0 * PI * 440.0 * t) * 0.5 * 32767.0).roundToInt().toShort()
            input[i * 2] = v
            input[i * 2 + 1] = v
        }

        val out = convertContiguous(sr, 2, input)
        assertEquals(16_000, out.size)
        val rms = computeRms(out, startIndex = 16)
        assertTrue("Expected RMS ~0.353, got $rms", rms > 0.30 && rms < 0.40)
    }

    @Test
    fun downmixes48kStereoWithSingleActiveChannel() {
        val sr = 48_000
        val frames = sr
        val input = ShortArray(frames * 2)
        for (i in 0 until frames) {
            val t = i.toDouble() / sr.toDouble()
            val v = (sin(2.0 * PI * 440.0 * t) * 0.8 * 32767.0).roundToInt().toShort()
            input[i * 2] = v
            input[i * 2 + 1] = 0
        }

        val out = convertContiguous(sr, 2, input)
        assertEquals(16_000, out.size)
        // 0.8 amplitude halved across 2 channels -> peak 0.4 -> RMS ~0.283
        val rms = computeRms(out, startIndex = 16)
        assertTrue("Expected RMS ~0.283, got $rms", rms > 0.24 && rms < 0.32)
    }

    @Test
    fun downsamples44100StereoConstantAndSineTo16kMono() {
        val sr = 44_100
        val frames = sr // 1 second
        val constantInput = ShortArray(frames * 2) { 10_000 }
        val constOut = convertContiguous(sr, 2, constantInput)
        assertEquals(16_000, constOut.size)
        // Allow 31-tap FIR filter warmup before checking steady state
        assertTrue(constOut.drop(16).all { abs(it - 10_000) <= 2 })

        val sineInput = ShortArray(frames * 2)
        for (i in 0 until frames) {
            val t = i.toDouble() / sr.toDouble()
            val v = (sin(2.0 * PI * 440.0 * t) * 0.5 * 32767.0).roundToInt().toShort()
            sineInput[i * 2] = v
            sineInput[i * 2 + 1] = v
        }
        val sineOut = convertContiguous(sr, 2, sineInput)
        assertEquals(16_000, sineOut.size)
        val rms = computeRms(sineOut, startIndex = 16)
        assertTrue("Expected RMS ~0.353, got $rms", rms > 0.30 && rms < 0.40)
    }

    @Test
    fun downsamples48kMonoTo16kMono() {
        val sr = 48_000
        val frames = sr
        val input = ShortArray(frames) { i ->
            val t = i.toDouble() / sr.toDouble()
            (sin(2.0 * PI * 440.0 * t) * 0.5 * 32767.0).roundToInt().toShort()
        }

        val out = convertContiguous(sr, 1, input)
        assertEquals(16_000, out.size)
        val rms = computeRms(out, startIndex = 16)
        assertTrue("Expected RMS ~0.353, got $rms", rms > 0.30 && rms < 0.40)
    }

    @Test
    fun passesThrough16kMonoUnchanged() {
        val input = ShortArray(1024) { i -> ((i * 73) % 20_000 - 10_000).toShort() }
        val out = convertContiguous(16_000, 1, input)
        assertArrayEquals(input, out)
    }

    @Test
    fun streamingOddChunksMatchesContiguousOutput() {
        val oddSplits = intArrayOf(1, 3, 7, 15, 31, 65, 127, 513)

        // 48k stereo
        val input48 = ShortArray(48_000 * 2) { i ->
            val frame = i / 2
            val t = frame.toDouble() / 48_000.0
            (sin(2.0 * PI * 523.25 * t) * 0.6 * 32767.0).roundToInt().toShort()
        }
        assertArrayEquals(
            convertContiguous(48_000, 2, input48),
            convertStreaming(48_000, 2, input48, oddSplits),
        )

        // 44.1k stereo
        val input44 = ShortArray(44_100 * 2) { i ->
            val frame = i / 2
            val t = frame.toDouble() / 44_100.0
            (sin(2.0 * PI * 392.0 * t) * 0.6 * 32767.0).roundToInt().toShort()
        }
        assertArrayEquals(
            convertContiguous(44_100, 2, input44),
            convertStreaming(44_100, 2, input44, oddSplits),
        )
    }

    @Test
    fun attenuatesHighFrequencyAliasingAt48k() {
        val sr = 48_000
        val frames = sr

        // 13 kHz would alias to 3 kHz (inside Shazam's band) without an anti-aliasing filter.
        val highFreq = ShortArray(frames) { i ->
            val t = i.toDouble() / sr.toDouble()
            (sin(2.0 * PI * 13_000.0 * t) * 0.5 * 32767.0).roundToInt().toShort()
        }
        val highOut = convertContiguous(sr, 1, highFreq)
        val highRms = computeRms(highOut, startIndex = 32)
        assertTrue("Expected >40dB stopband attenuation (RMS < 0.005), got $highRms", highRms < 0.005)

        val passband = ShortArray(frames) { i ->
            val t = i.toDouble() / sr.toDouble()
            (sin(2.0 * PI * 1_000.0 * t) * 0.5 * 32767.0).roundToInt().toShort()
        }
        val passOut = convertContiguous(sr, 1, passband)
        val passRms = computeRms(passOut, startIndex = 32)
        assertTrue("Expected passband RMS ~0.35, got $passRms", passRms > 0.30 && passRms < 0.40)
    }

    @Test
    fun normalizeForRecognitionLeavesLoudSignalsUnchanged() {
        val loud = listOf<Short>(0, 8_000, -12_000, 4_000)
        val normalized = AudioCaptureManager.normalizeForRecognition(loud)
        assertEquals(loud, normalized)
    }

    @Test
    fun normalizeForRecognitionBoostsQuietSignalsWithoutClipping() {
        val quiet = listOf<Short>(0, 500, -500, 250)
        val normalized = AudioCaptureManager.normalizeForRecognition(quiet)
        val maxAbs = normalized.maxOf { abs(it.toInt()) }
        assertTrue("Expected boosted peak in (5000..16000], got $maxAbs", maxAbs in 5_001..16_000)
        assertEquals(6_000.toShort(), normalized[1]) // 500 * 12.0 capped gain = 6000
    }

    @Test
    fun normalizeForRecognitionCapsGainAndPreservesSilence() {
        val silence = listOf<Short>(0, 0, 0, 0)
        assertEquals(silence, AudioCaptureManager.normalizeForRecognition(silence))

        val tiny = listOf<Short>(100, -100, 50)
        val boosted = AudioCaptureManager.normalizeForRecognition(tiny)
        assertEquals(listOf<Short>(1_200, -1_200, 600), boosted)

        val medium = listOf<Short>(4_000, -2_000)
        val medBoosted = AudioCaptureManager.normalizeForRecognition(medium)
        assertEquals(listOf<Short>(16_000, -8_000), medBoosted)
    }
}
