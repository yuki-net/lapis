package net.yukinet.lapis.shared.excalidraw

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.double
import kotlinx.serialization.json.float
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject
import net.yukinet.lapis.shared.platform.currentTimeMillis
import kotlin.random.Random

data class ExcalidrawPoint(val x: Float, val y: Float)

data class ExcalidrawElement(
    val raw: JsonObject,
    val id: String,
    val type: String,
    val x: Float,
    val y: Float,
    val width: Float,
    val height: Float,
    val angle: Float,
    val strokeColor: String,
    val backgroundColor: String,
    val strokeWidth: Float,
    val fillStyle: String,
    val roughness: Float,
    val opacity: Float,
    val isDeleted: Boolean,
    val points: List<ExcalidrawPoint>,
    val text: String,
    val fontSize: Float,
    val fontFamily: Int,
    val version: Int,
    val seed: Int,
) {
    val isLinear: Boolean get() = type == "line" || type == "arrow"
    val isFreedraw: Boolean get() = type == "freedraw"
    val isText: Boolean get() = type == "text"
}

/**
 * Lossless wrapper around an Excalidraw JSON v2 document.
 * Unknown root/element properties, appState and files are preserved verbatim
 * when elements are created, modified or deleted.
 */
class ExcalidrawDocument private constructor(private val root: JsonObject) {
    val rawRoot: JsonObject get() = root
    val appState: JsonObject get() = root["appState"] as? JsonObject ?: JsonObject(emptyMap())
    val files: JsonObject get() = root["files"] as? JsonObject ?: JsonObject(emptyMap())

    private val rawElements: List<JsonObject>
        get() = (root["elements"] as? JsonArray)?.mapNotNull { it as? JsonObject }.orEmpty()

    val elements: List<ExcalidrawElement>
        get() = rawElements.map(::parseElement)

    val renderableElements: List<ExcalidrawElement>
        get() = elements.filter { !it.isDeleted }

    fun serialize(pretty: Boolean = true): String {
        val json = Json {
            this.prettyPrint = pretty
            encodeDefaults = true
            explicitNulls = true
        }
        return json.encodeToString(JsonObject.serializer(), root)
    }

    fun elementById(id: String): ExcalidrawElement? = elements.firstOrNull { it.id == id }

    fun addElements(newElements: List<ExcalidrawElement>): ExcalidrawDocument =
        addRawElements(newElements.map { it.raw })

    fun addRawElements(newElements: List<JsonObject>): ExcalidrawDocument {
        val updated = rawElements + newElements
        return copyWith(elements = updated)
    }

    fun updateElement(id: String, transform: (JsonObject) -> JsonObject): ExcalidrawDocument {
        var changed = false
        val updated = rawElements.map { element ->
            if (element.string("id") == id) {
                changed = true
                transform(element)
            } else {
                element
            }
        }
        return if (changed) copyWith(elements = updated) else this
    }

    fun moveElement(id: String, newX: Float, newY: Float): ExcalidrawDocument =
        updateElement(id) { element ->
            element.bumpVersion().withField("x", newX.toDouble()).withField("y", newY.toDouble())
        }

    fun updatePoints(id: String, points: List<ExcalidrawPoint>, width: Float, height: Float): ExcalidrawDocument =
        updateElement(id) { element ->
            element.bumpVersion()
                .withJsonArrayField("points") {
                    points.forEach { p ->
                        add(buildJsonArray { add(JsonPrimitive(p.x.toDouble())); add(JsonPrimitive(p.y.toDouble())) })
                    }
                }
                .withField("width", width.toDouble())
                .withField("height", height.toDouble())
        }

    fun deleteElement(id: String): ExcalidrawDocument =
        updateElement(id) { element ->
            element.bumpVersion().withField("isDeleted", true)
        }

    fun restoreElement(id: String): ExcalidrawDocument =
        updateElement(id) { element ->
            element.bumpVersion().withField("isDeleted", false)
        }

    fun updateStyle(
        id: String,
        strokeColor: String? = null,
        backgroundColor: String? = null,
        strokeWidth: Float? = null,
        opacity: Float? = null,
    ): ExcalidrawDocument = updateElement(id) { element ->
        var next = element.bumpVersion()
        if (strokeColor != null) next = next.withField("strokeColor", strokeColor)
        if (backgroundColor != null) next = next.withField("backgroundColor", backgroundColor)
        if (strokeWidth != null) next = next.withField("strokeWidth", strokeWidth.toDouble())
        if (opacity != null) next = next.withField("opacity", opacity.toDouble())
        next
    }

    private fun copyWith(elements: List<JsonObject>): ExcalidrawDocument {
        val updatedRoot = buildJsonObject {
            for ((key, value) in root) {
                if (key == "elements") {
                    put("elements", JsonArray(elements))
                } else {
                    put(key, deepCopy(value))
                }
            }
            if ("elements" !in root) {
                put("elements", JsonArray(elements))
            }
        }
        return ExcalidrawDocument(updatedRoot)
    }

    private fun deepCopy(element: JsonElement): JsonElement = element

    companion object {
        private const val DEFAULT_APP_STATE = """{"gridSize":null,"viewBackgroundColor":"#ffffff"}"""

        fun parse(text: String): ExcalidrawDocument {
            val parsed = runCatching { Json.parseToJsonElement(text) }.getOrNull()
            val obj = parsed as? JsonObject ?: throw IllegalArgumentException("Invalid .excalidraw JSON")
            // Do not mutate the root while merely loading: unknown fields stay intact.
            return ExcalidrawDocument(obj)
        }

        fun parseOrEmpty(text: String): ExcalidrawDocument =
            runCatching { parse(text) }.getOrElse { empty() }

        fun empty(): ExcalidrawDocument {
            val appState = Json.parseToJsonElement(DEFAULT_APP_STATE).jsonObject
            val root = buildJsonObject {
                put("type", "excalidraw")
                put("version", 2)
                put("source", "lapis")
                put("elements", JsonArray(emptyList()))
                put("appState", appState)
                put("files", JsonObject(emptyMap()))
            }
            return ExcalidrawDocument(root)
        }

        fun isExcalidrawDocument(text: String): Boolean {
            val obj = runCatching { Json.parseToJsonElement(text) }.getOrNull() as? JsonObject ?: return false
            return obj["elements"] is JsonArray
        }

        fun newRectangle(
            x: Float,
            y: Float,
            width: Float,
            height: Float,
            strokeColor: String = "#1e1e1e",
            backgroundColor: String = "transparent",
            strokeWidth: Float = 2f,
        ): ExcalidrawElement = shape("rectangle", x, y, width, height, strokeColor, backgroundColor, strokeWidth)

        fun newEllipse(
            x: Float,
            y: Float,
            width: Float,
            height: Float,
            strokeColor: String = "#1e1e1e",
            backgroundColor: String = "transparent",
            strokeWidth: Float = 2f,
        ): ExcalidrawElement = shape("ellipse", x, y, width, height, strokeColor, backgroundColor, strokeWidth)

        fun newDiamond(
            x: Float,
            y: Float,
            width: Float,
            height: Float,
            strokeColor: String = "#1e1e1e",
            backgroundColor: String = "transparent",
            strokeWidth: Float = 2f,
        ): ExcalidrawElement = shape("diamond", x, y, width, height, strokeColor, backgroundColor, strokeWidth)

        fun newLine(
            x: Float,
            y: Float,
            points: List<ExcalidrawPoint>,
            strokeColor: String = "#1e1e1e",
            strokeWidth: Float = 2f,
        ): ExcalidrawElement = linear("line", x, y, points, strokeColor, strokeWidth)

        fun newArrow(
            x: Float,
            y: Float,
            points: List<ExcalidrawPoint>,
            strokeColor: String = "#1e1e1e",
            strokeWidth: Float = 2f,
        ): ExcalidrawElement = linear("arrow", x, y, points, strokeColor, strokeWidth)

        fun newFreedraw(
            x: Float,
            y: Float,
            points: List<ExcalidrawPoint>,
            strokeColor: String = "#1e1e1e",
            strokeWidth: Float = 2f,
        ): ExcalidrawElement {
            val width = (points.maxOfOrNull { it.x } ?: 0f) - (points.minOfOrNull { it.x } ?: 0f)
            val height = (points.maxOfOrNull { it.y } ?: 0f) - (points.minOfOrNull { it.y } ?: 0f)
            val raw = baseElement(
                type = "freedraw",
                x = x,
                y = y,
                width = width,
                height = height,
                strokeColor = strokeColor,
                backgroundColor = "transparent",
                strokeWidth = strokeWidth,
            ).merging {
                putJsonArray("points") {
                    points.forEach { p ->
                        add(buildJsonArray { add(JsonPrimitive(p.x.toDouble())); add(JsonPrimitive(p.y.toDouble())) })
                    }
                }
                putJsonArray("pressures") {
                    points.forEach { add(JsonPrimitive(0.5)) }
                }
                put("simulatePressure", false)
                put("lastCommittedPoint", JsonNull)
            }
            return parseElement(raw)
        }

        fun newText(
            x: Float,
            y: Float,
            text: String,
            fontSize: Float = 20f,
            strokeColor: String = "#1e1e1e",
        ): ExcalidrawElement {
            val lines = text.lines().ifEmpty { listOf("") }
            val width = (lines.maxOfOrNull { it.length } ?: 1) * fontSize * 0.62f
            val height = lines.size * fontSize * 1.25f
            val raw = baseElement(
                type = "text",
                x = x,
                y = y,
                width = width.coerceAtLeast(fontSize * 0.6f),
                height = height.coerceAtLeast(fontSize * 1.25f),
                strokeColor = strokeColor,
                backgroundColor = "transparent",
                strokeWidth = 1f,
            ).merging {
                put("text", text)
                put("fontSize", fontSize.toDouble())
                put("fontFamily", 1)
                put("textAlign", "left")
                put("verticalAlign", "top")
                put("containerId", JsonNull)
                put("originalText", text)
                put("autoResize", true)
                put("lineHeight", 1.25)
            }
            return parseElement(raw)
        }

        private fun shape(
            type: String,
            x: Float,
            y: Float,
            width: Float,
            height: Float,
            strokeColor: String,
            backgroundColor: String,
            strokeWidth: Float,
        ): ExcalidrawElement {
            val raw = baseElement(
                type = type,
                x = x,
                y = y,
                width = width,
                height = height,
                strokeColor = strokeColor,
                backgroundColor = backgroundColor,
                strokeWidth = strokeWidth,
            ).merging {
                putJsonObject("roundness") {
                    put("type", 3)
                }
            }
            return parseElement(raw)
        }

        private fun linear(
            type: String,
            x: Float,
            y: Float,
            points: List<ExcalidrawPoint>,
            strokeColor: String,
            strokeWidth: Float,
        ): ExcalidrawElement {
            val width = (points.maxOfOrNull { it.x } ?: 0f) - (points.minOfOrNull { it.x } ?: 0f)
            val height = (points.maxOfOrNull { it.y } ?: 0f) - (points.minOfOrNull { it.y } ?: 0f)
            val raw = baseElement(
                type = type,
                x = x,
                y = y,
                width = width,
                height = height,
                strokeColor = strokeColor,
                backgroundColor = "transparent",
                strokeWidth = strokeWidth,
            ).merging {
                putJsonArray("points") {
                    points.forEach { p ->
                        add(buildJsonArray { add(JsonPrimitive(p.x.toDouble())); add(JsonPrimitive(p.y.toDouble())) })
                    }
                }
                put("startBinding", JsonNull)
                put("endBinding", JsonNull)
                put("startArrowhead", JsonNull)
                put("endArrowhead", if (type == "arrow") JsonPrimitive("arrow") else JsonNull)
                put("lastCommittedPoint", JsonNull)
                put("elbowed", false)
            }
            return parseElement(raw)
        }

        private fun baseElement(
            type: String,
            x: Float,
            y: Float,
            width: Float,
            height: Float,
            strokeColor: String,
            backgroundColor: String,
            strokeWidth: Float,
        ): JsonObject {
            val now = currentTimeMillis()
            return buildJsonObject {
                put("id", nextId())
                put("type", type)
                put("x", x.toDouble())
                put("y", y.toDouble())
                put("width", width.toDouble())
                put("height", height.toDouble())
                put("angle", 0)
                put("strokeColor", strokeColor)
                put("backgroundColor", backgroundColor)
                put("fillStyle", "solid")
                put("strokeWidth", strokeWidth.toDouble())
                put("strokeStyle", "solid")
                put("roughness", 1)
                put("opacity", 100)
                putJsonArray("groupIds") { }
                put("frameId", JsonNull)
                put("roundness", JsonNull)
                put("seed", Random.nextInt(1, Int.MAX_VALUE))
                put("version", 1)
                put("versionNonce", Random.nextInt())
                put("isDeleted", false)
                put("boundElements", JsonNull)
                put("updated", now)
                put("link", JsonNull)
                put("locked", false)
            }
        }

        private fun JsonObject.merging(block: kotlinx.serialization.json.JsonObjectBuilder.() -> Unit): JsonObject =
            buildJsonObject {
                for ((k, v) in this@merging) put(k, v)
                block()
            }

        private fun nextId(): String {
            val chars = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
            return buildString(20) {
                repeat(20) { append(chars[Random.nextInt(chars.length)]) }
            }
        }

        internal fun parseElement(raw: JsonObject): ExcalidrawElement {
            val points = (raw["points"] as? JsonArray)?.mapNotNull { item ->
                val arr = item as? JsonArray ?: return@mapNotNull null
                val x = (arr.getOrNull(0) as? JsonPrimitive)?.floatOrNull ?: return@mapNotNull null
                val y = (arr.getOrNull(1) as? JsonPrimitive)?.floatOrNull ?: return@mapNotNull null
                ExcalidrawPoint(x, y)
            }.orEmpty()
            return ExcalidrawElement(
                raw = raw,
                id = raw.string("id"),
                type = raw.string("type", "rectangle"),
                x = raw.float("x"),
                y = raw.float("y"),
                width = raw.float("width"),
                height = raw.float("height"),
                angle = raw.float("angle"),
                strokeColor = raw.string("strokeColor", "#1e1e1e"),
                backgroundColor = raw.string("backgroundColor", "transparent"),
                strokeWidth = raw.float("strokeWidth", 1f),
                fillStyle = raw.string("fillStyle", "solid"),
                roughness = raw.float("roughness", 1f),
                opacity = raw.float("opacity", 100f),
                isDeleted = (raw["isDeleted"] as? JsonPrimitive)?.booleanOrNull ?: false,
                points = points,
                text = raw.string("text", ""),
                fontSize = raw.float("fontSize", 20f),
                fontFamily = (raw["fontFamily"] as? JsonPrimitive)?.intOrNull ?: 1,
                version = (raw["version"] as? JsonPrimitive)?.intOrNull ?: 1,
                seed = (raw["seed"] as? JsonPrimitive)?.intOrNull ?: 0,
            )
        }

        private fun JsonObject.string(key: String, default: String = ""): String =
            (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content ?: default

        private fun JsonObject.float(key: String, default: Float = 0f): Float =
            (this[key] as? JsonPrimitive)?.floatOrNull ?: default

        private fun JsonObject.withField(key: String, value: Boolean): JsonObject = buildJsonObject {
            for ((k, v) in this@withField) if (k != key) put(k, v)
            put(key, value)
        }

        private fun JsonObject.withField(key: String, value: String): JsonObject = buildJsonObject {
            for ((k, v) in this@withField) if (k != key) put(k, v)
            put(key, value)
        }

        private fun JsonObject.withField(key: String, value: Double): JsonObject = buildJsonObject {
            for ((k, v) in this@withField) if (k != key) put(k, v)
            put(key, value)
        }

        private fun JsonObject.withField(key: String, value: Int): JsonObject = buildJsonObject {
            for ((k, v) in this@withField) if (k != key) put(k, v)
            put(key, value)
        }

        private fun JsonObject.withField(key: String, value: Long): JsonObject = buildJsonObject {
            for ((k, v) in this@withField) if (k != key) put(k, v)
            put(key, value)
        }

        private fun JsonObject.withJsonArrayField(
            key: String,
            builder: kotlinx.serialization.json.JsonArrayBuilder.() -> Unit,
        ): JsonObject = buildJsonObject {
            for ((k, v) in this@withJsonArrayField) if (k != key) put(k, v)
            putJsonArray(key, builder)
        }

        private fun JsonObject.bumpVersion(): JsonObject {
            val version = (this["version"] as? JsonPrimitive)?.intOrNull ?: 1
            return this
                .withField("version", version + 1)
                .withField("versionNonce", Random.nextInt())
                .withField("updated", currentTimeMillis())
        }
    }
}

