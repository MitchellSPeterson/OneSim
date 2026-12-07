package onesim.compose

import androidx.activity.BackEventCompat
import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.jsonString
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.BitmapStorage
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.AndroidViewConfiguration
import androidx.compose.ui.platform.ViewConfiguration
import androidx.compose.ui.unit.Density
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob

/**
 * Shared state and tree serialization for the Compose guest (JVM wire host and Kotlin/Wasm browser target).
 */
object Guest {
    /** `isSystemInDarkTheme()`; updated by the host environment. */
    val dark = mutableStateOf(false)
    private val screenWidthState = mutableStateOf(411.42856f)
    private val screenHeightState = mutableStateOf(923.4286f)

    /** Screen size in dp (`SIMCORE_VIEWPORT`; Pixel 10a 411 x 923), as `LocalConfiguration.screenWidthDp` reads it. */
    var screenWidth: Float
        get() = screenWidthState.value
        set(value) {
            screenWidthState.value = value
        }

    var screenHeight: Float
        get() = screenHeightState.value
        set(value) {
            screenHeightState.value = value
        }

    /** Set the screen size (dp); ignored unless both sides are positive. */
    fun setViewport(width: Float, height: Float) {
        if (width > 0f && height > 0f) {
            screenWidth = width
            screenHeight = height
        }
    }

    private val insetTopState = mutableStateOf(0f)
    private val insetBottomState = mutableStateOf(0f)

    var insetTop: Float
        get() = insetTopState.value
        set(value) {
            insetTopState.value = value
        }

    var insetBottom: Float
        get() = insetBottomState.value
        set(value) {
            insetBottomState.value = value
        }

    /** Device pixels per dp (`SIMCORE_SCALE`; Pixel 10a 2.625). Pointer input works in pixels. */
    var density: Float = 2.625f
        set(value) {
            field = value
            densityObject = Density(value)
            viewConfiguration = AndroidViewConfiguration(value)
        }
    var densityObject: Density = Density(density)
        private set
    var viewConfiguration: ViewConfiguration = AndroidViewConfiguration(density)
        private set

    /**
     * Scope of node coroutines (pointer input handlers, indications, drags): the guest loop's dispatcher and frame clock,
     * supervised so a throwing handler is reported instead of ending the app.
     */
    var scope: CoroutineScope = CoroutineScope(SupervisorJob())

    internal var logSink: (String) -> Unit = { println(it) }
    internal var uriSink: (String) -> Unit = {}
    internal var measureTextSink: (String) -> String = { error("Text measurement requires a running OneSim host") }

    /** Guest → host lines other than trees (`{"type":"event",...}`). */
    var messageSink: (String) -> Unit = {}

    /** The running activity (system back goes to its `onBackPressedDispatcher`). */
    var activity: ComponentActivity? = null
        internal set

    /** Reports an exception thrown by app code outside composition (input handlers). */
    var errorSink: (String) -> Unit = { logSink(it) }

    internal var content: (@Composable () -> Unit)? = null
    val root = LayoutNode("Box")
    var version = 0L
        internal set
    private var callbacks = Tables()
    private var lastTree = ""
    private data class FontAsset(val signature: String, val data: String)
    data class FontResourceFace(val id: Int, val weight: Int, val italic: Boolean, val index: Int)
    private val fontAssets = mutableMapOf<Int, FontAsset>()
    private val fontFamilies = mutableMapOf<Int, List<FontResourceFace>>()
    private val providerFallbacks = mutableMapOf<Int, String>()
    private val fontResources = mutableMapOf<String, String>()
    private val images = mutableMapOf<Int, ImageBitmap>()

    fun registerImageResource(id: Int, width: Int, height: Int, hasAlpha: Boolean, argb: String): Int {
        val bytes = kotlin.io.encoding.Base64.decode(argb)
        val pixels = IntArray(width * height) { i ->
            val at = i * 4
            (0..3).fold(0) { pixel, channel -> (pixel shl 8) or (bytes[at + channel].toInt() and 255) }
        }
        images[id] = BitmapStorage(width, height, hasAlpha, pixels)
        return id
    }

    internal fun imageResource(id: Int): ImageBitmap =
        requireNotNull(images[id]) { "Invalid drawable resource ID: $id" }

    internal fun fontResourcesJson() = fontResources.entries.joinToString(
        prefix = "{", postfix = "}",
    ) { (family, faces) -> "${jsonString(family)}:$faces" }

    /** Called by the source-only build's generated R.font declarations. */
    fun registerFontResource(id: Int, signature: String, data: String): Int {
        fontAssets[id] = FontAsset(signature, data)
        return id
    }

    fun registerFontFamilyResource(id: Int, faces: List<FontResourceFace>): Int {
        fontFamilies[id] = faces
        return id
    }

    fun registerFontProviderFallback(id: Int, family: String): Int {
        providerFallbacks[id] = family
        return id
    }

    internal fun fontFamily(fonts: List<Font>): String {
        val faces = fonts.flatMap { font ->
            fontFamilies[font.resId] ?: listOfNotNull(
                fontAssets[font.resId]?.let { FontResourceFace(font.resId, font.weight.weight, font.style == FontStyle.Italic, 0) }
            )
        }
        if (faces.isEmpty()) return fonts.firstNotNullOfOrNull { providerFallbacks[it.resId] }?.let { "system:$it" } ?: "default"
        val assets = faces.map { fontAssets.getValue(it.id) }
        val name = faces.zip(assets).joinToString(prefix = "onesim:", separator = ":") { (face, asset) ->
            "${asset.signature}-${face.weight}-${face.italic}-${face.index}"
        }
        fontResources.getOrPut(name) {
            faces.zip(assets).joinToString(prefix = "[", postfix = "]") { (face, asset) ->
                """{"data":"${asset.data}","weight":${face.weight},"italic":${face.italic},"index":${face.index}}"""
            }
        }
        return name
    }

    fun setContent(c: @Composable () -> Unit) {
        // Window-level layers (dialogs, modal rails) are drawn over the app's content.
        content = {
            c()
            OverlayHost()
        }
    }

    internal fun log(line: String) = logSink(line)

    fun openUri(uri: String) {
        require(uri.substringBefore(':').lowercase() in setOf("http", "https", "mailto", "tel")) { "Unsupported URI scheme" }
        uriSink(uri)
    }

    internal fun reset() {
        content = null
        activity = null
        Overlays.entries.clear()
        root.children.clear()
        version = 0L
        for (state in callbacks.live) state.detachOnce()
        callbacks = Tables()
        Pointers.reset()
        lastTree = ""
    }

    fun startActivity(activity: ComponentActivity): @Composable () -> Unit {
        this.activity = activity
        activity.onCreate(null)
        activity.onStart()
        activity.onResume()
        return content ?: error("${activity::class.simpleName ?: "Activity"} did not call setContent { }")
    }

    /** Serialize the composed tree and refresh wire callback tables. Returns null if unchanged and `!force`. */
    fun serialize(force: Boolean): String? {
        val handlers = Tables()
        val sb = StringBuilder()
        root.props = if (fontResources.isEmpty()) "" else "\"fontResources\":${fontResourcesJson()}"
        root.toJson("root", handlers, sb)
        val tree = sb.toString()
        // Callbacks can change while their wire IDs stay the same.
        for (state in callbacks.live) if (state !in handlers.live) state.detachOnce()
        callbacks = handlers
        if (!force && tree == lastTree) return null
        lastTree = tree
        version++
        return tree
    }

    internal fun gestureTarget(key: String): PointerTarget? = callbacks.gestures[key]

    fun dispatchAction(id: Long) {
        callbacks.actions[id]?.invoke()
    }

    fun dispatchTextInput(field: Long, text: String) {
        callbacks.inputs[field]?.invoke(text)
    }

    fun dispatchTextClick(id: Long, offset: Int) {
        callbacks.textClicks[id]?.invoke(offset)
    }

    fun dispatchTextLayouts(message: String) {
        val layouts = Regex("""\{\s*"id"\s*:\s*(\d+)\s*,\s*"geometry"\s*:\s*"([^"\\]*)"\s*\}""")
        for (layout in layouts.findAll(message)) {
            val id = layout.groupValues[1].toLongOrNull() ?: continue
            callbacks.textLayouts[id]?.invoke(layout.groupValues[2])
        }
    }

    /** Called by `ComponentActivity.finish()`: the host is told the activity would close. */
    internal fun activityFinished() {
        log("activity finished (system back with no enabled OnBackPressedCallback)")
        messageSink("""{"type":"event","name":"activity.finished","detail":{}}""")
    }

    /**
     * One `back` message (protocol section X) to the activity's `OnBackPressedDispatcher`: a predictive back gesture's
     * start / progress / cancel / commit, or the back key (a lone commit).
     */
    fun dispatchBack(m: Map<*, *>) {
        val dispatcher = activity?.onBackPressedDispatcher ?: return
        val phase = m["phase"] as? String ?: return
        val edge = when (m["edge"]) {
            "left" -> BackEventCompat.EDGE_LEFT
            "right" -> BackEventCompat.EDGE_RIGHT
            else -> BackEventCompat.EDGE_NONE
        }
        val progress = ((m["progress"] as? Double) ?: 0.0).toFloat().coerceIn(0f, 1f)
        val x = ((m["x"] as? Double) ?: 0.0).toFloat() * density
        val y = ((m["y"] as? Double) ?: 0.0).toFloat() * density
        val event = BackEventCompat(x, y, progress, edge, ((m["time"] as? Double) ?: 0.0).toLong())
        when (phase) {
            "start" -> dispatcher.dispatchOnBackStarted(event)
            "progress" -> dispatcher.dispatchOnBackProgressed(event)
            "cancel" -> dispatcher.dispatchOnBackCancelled()
            "commit" -> dispatcher.onBackPressed()
        }
    }

    /** One `gesture` message (protocol section L): touches on the pointer input targets it names. On the web bridge
     * other host messages share the channel: `back` (section X) goes to [dispatchBack]; one this guest does not take
     * (`scene_phase`) is ignored, as the JVM guest ignores it. */
    fun dispatchGesture(json: String) {
        val m = Json.parse(json) as? Map<*, *> ?: return
        if (m["type"] == "back") return dispatchBack(m)
        if (m["type"] != "gesture") return
        val phase = m["phase"] as? String ?: return
        val time = ((m["time"] as? Double) ?: 0.0).toLong()
        val points = (m["points"] as? List<*>).orEmpty().mapNotNull { p ->
            val xy = p as? List<*> ?: return@mapNotNull null
            Offset(((xy.getOrNull(0) as? Double) ?: return@mapNotNull null).toFloat(), ((xy.getOrNull(1) as? Double) ?: return@mapNotNull null).toFloat())
        }
        val targets = (m["targets"] as? List<*>).orEmpty().mapNotNull { t ->
            val o = t as? Map<*, *> ?: return@mapNotNull null
            val key = o["key"] as? String ?: return@mapNotNull null
            val f = (o["frame"] as? List<*>).orEmpty().map { ((it as? Double) ?: 0.0).toFloat() }
            if (f.size < 4) null else key to f.toFloatArray()
        }
        Pointers.dispatch(phase, time, points, targets)
    }
}
