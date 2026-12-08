package app.whelk.ui.sync

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.graphics.ImageFormat
import android.graphics.Matrix
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.ImageReader
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.util.Size
import android.view.Surface
import android.view.TextureView
import zxingcpp.BarcodeReader
import kotlin.math.max

internal class QrCameraView(
    context: Context,
) : TextureView(context),
    TextureView.SurfaceTextureListener {
    var onScan: (String) -> Unit = {}
    var onUnavailable: () -> Unit = {}

    private val reader =
        BarcodeReader(
            BarcodeReader.Options().apply { formats = setOf(BarcodeReader.Format.QR_CODE) },
        )
    private val main = Handler(Looper.getMainLooper())
    private var thread: HandlerThread? = null
    private var handler: Handler? = null
    private var camera: CameraDevice? = null
    private var session: CameraCaptureSession? = null
    private var images: ImageReader? = null
    private var previewSize = Size(4, 3)

    @Volatile private var closed = false

    @Volatile private var delivered = false
    private var lastDecode = 0L

    init {
        surfaceTextureListener = this
    }

    override fun onMeasure(
        widthSpec: Int,
        heightSpec: Int,
    ) {
        val width = MeasureSpec.getSize(widthSpec)
        val height = MeasureSpec.getSize(heightSpec)
        val landscape = isLandscape()
        val ratioWidth = if (landscape) previewSize.width else previewSize.height
        val ratioHeight = if (landscape) previewSize.height else previewSize.width
        if (width * ratioHeight < height * ratioWidth) {
            setMeasuredDimension(width, width * ratioHeight / ratioWidth)
        } else {
            setMeasuredDimension(height * ratioWidth / ratioHeight, height)
        }
    }

    override fun onSurfaceTextureAvailable(
        texture: SurfaceTexture,
        width: Int,
        height: Int,
    ) = open(texture)

    override fun onSurfaceTextureSizeChanged(
        texture: SurfaceTexture,
        width: Int,
        height: Int,
    ) = applyTransform(width, height)

    override fun onSurfaceTextureDestroyed(texture: SurfaceTexture): Boolean {
        release()
        return true
    }

    override fun onSurfaceTextureUpdated(texture: SurfaceTexture) = Unit

    override fun onDetachedFromWindow() {
        release()
        super.onDetachedFromWindow()
    }

    private fun isLandscape(): Boolean {
        val rotation = display?.rotation ?: Surface.ROTATION_0
        return rotation == Surface.ROTATION_90 || rotation == Surface.ROTATION_270
    }

    private fun applyTransform(
        viewWidth: Int,
        viewHeight: Int,
    ) {
        val rotation = display?.rotation ?: Surface.ROTATION_0
        if (!isLandscape()) {
            setTransform(null)
            return
        }
        val viewRect = RectF(0f, 0f, viewWidth.toFloat(), viewHeight.toFloat())
        val bufferRect = RectF(0f, 0f, previewSize.height.toFloat(), previewSize.width.toFloat())
        bufferRect.offset(viewRect.centerX() - bufferRect.centerX(), viewRect.centerY() - bufferRect.centerY())
        val matrix = Matrix()
        matrix.setRectToRect(viewRect, bufferRect, Matrix.ScaleToFit.FILL)
        val scale = max(viewHeight.toFloat() / previewSize.height, viewWidth.toFloat() / previewSize.width)
        matrix.postScale(scale, scale, viewRect.centerX(), viewRect.centerY())
        matrix.postRotate(90f * (rotation - 2), viewRect.centerX(), viewRect.centerY())
        setTransform(matrix)
    }

    @SuppressLint("MissingPermission")
    private fun open(texture: SurfaceTexture) {
        val manager = context.getSystemService(CameraManager::class.java)
        val id =
            runCatching {
                manager.cameraIdList.firstOrNull {
                    manager.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING) ==
                        CameraCharacteristics.LENS_FACING_BACK
                } ?: manager.cameraIdList.firstOrNull()
            }.getOrNull()
        val sizes =
            id
                ?.let { manager.getCameraCharacteristics(it) }
                ?.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
                ?.getOutputSizes(ImageFormat.YUV_420_888)
        val size = sizes?.filter { it.width <= SCAN_WIDTH_LIMIT }?.maxByOrNull { it.width * it.height }
        if (id == null || size == null) {
            main.post(onUnavailable)
            return
        }
        previewSize = size
        texture.setDefaultBufferSize(size.width, size.height)
        requestLayout()
        val worker = HandlerThread("qr-camera").also { it.start() }
        thread = worker
        val workerHandler = Handler(worker.looper)
        handler = workerHandler
        images =
            ImageReader.newInstance(size.width, size.height, ImageFormat.YUV_420_888, 2).also {
                it.setOnImageAvailableListener(::decode, workerHandler)
            }
        runCatching { manager.openCamera(id, stateCallback, workerHandler) }
            .onFailure { main.post(onUnavailable) }
    }

    private val stateCallback =
        object : CameraDevice.StateCallback() {
            override fun onOpened(device: CameraDevice) {
                if (closed) {
                    device.close()
                    return
                }
                camera = device
                startSession(device)
            }

            override fun onDisconnected(device: CameraDevice) = device.close()

            override fun onError(
                device: CameraDevice,
                error: Int,
            ) {
                device.close()
                main.post(onUnavailable)
            }
        }

    @Suppress("DEPRECATION")
    private fun startSession(device: CameraDevice) {
        val texture = surfaceTexture ?: return
        val preview = Surface(texture)
        val target = images?.surface ?: return
        val request =
            device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW).apply {
                addTarget(preview)
                addTarget(target)
                set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE)
            }
        device.createCaptureSession(
            listOf(preview, target),
            object : CameraCaptureSession.StateCallback() {
                override fun onConfigured(configured: CameraCaptureSession) {
                    if (closed) return
                    session = configured
                    runCatching { configured.setRepeatingRequest(request.build(), null, handler) }
                }

                override fun onConfigureFailed(configured: CameraCaptureSession) {
                    main.post(onUnavailable)
                }
            },
            handler,
        )
        post { applyTransform(width, height) }
    }

    private fun decode(source: ImageReader) {
        val image = source.acquireLatestImage() ?: return
        try {
            val now = SystemClock.elapsedRealtime()
            if (delivered || closed || now - lastDecode < DECODE_INTERVAL_MS) return
            lastDecode = now
            val frameWidth = image.width
            val frameHeight = image.height
            val plane = image.planes[0]
            val luma = plane.buffer
            val stride = plane.rowStride
            val pixels = IntArray(frameWidth * frameHeight)
            for (y in 0 until frameHeight) {
                for (x in 0 until frameWidth) {
                    val value = luma.get(y * stride + x).toInt() and 0xFF
                    pixels[y * frameWidth + x] = OPAQUE or (value * 0x010101)
                }
            }
            val bitmap = Bitmap.createBitmap(pixels, frameWidth, frameHeight, Bitmap.Config.ARGB_8888)
            val text =
                reader
                    .read(bitmap, Rect(0, 0, frameWidth, frameHeight), 0)
                    .firstOrNull()
                    ?.text
                    ?.takeIf { it.isNotBlank() }
            bitmap.recycle()
            if (text != null) {
                delivered = true
                main.post { onScan(text) }
            }
        } finally {
            image.close()
        }
    }

    private fun release() {
        closed = true
        runCatching { session?.close() }
        runCatching { camera?.close() }
        runCatching { images?.close() }
        thread?.quitSafely()
        session = null
        camera = null
        images = null
        thread = null
    }

    private companion object {
        const val SCAN_WIDTH_LIMIT = 1280
        const val DECODE_INTERVAL_MS = 250L
        const val OPAQUE = 0xFF shl 24
    }
}
