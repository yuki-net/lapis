package net.yukinet.lapis.shared.excalidraw

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.float
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

class ExcalidrawDocumentTest {
    private val sample = """
        {
          "type": "excalidraw",
          "version": 2,
          "source": "https://excalidraw.com",
          "customRootField": {"keep": true},
          "elements": [
            {
              "id": "rect1",
              "type": "rectangle",
              "x": 10,
              "y": 20,
              "width": 100,
              "height": 50,
              "angle": 0,
              "strokeColor": "#1e1e1e",
              "backgroundColor": "transparent",
              "fillStyle": "solid",
              "strokeWidth": 2,
              "strokeStyle": "solid",
              "roughness": 1,
              "opacity": 100,
              "groupIds": [],
              "frameId": null,
              "roundness": {"type": 3},
              "seed": 42,
              "version": 3,
              "versionNonce": 123,
              "isDeleted": false,
              "boundElements": [{"id": "t1", "type": "text"}],
              "updated": 1700000000000,
              "link": null,
              "locked": false,
              "customElementField": ["preserve", "me"]
            },
            {
              "id": "t1",
              "type": "text",
              "x": 20,
              "y": 30,
              "width": 80,
              "height": 25,
              "text": "Hello",
              "fontSize": 20,
              "fontFamily": 1,
              "strokeColor": "#1e1e1e",
              "backgroundColor": "transparent",
              "version": 1,
              "versionNonce": 1,
              "isDeleted": false
            }
          ],
          "appState": {
            "viewBackgroundColor": "#fafafa",
            "gridSize": 20,
            "customAppState": 7
          },
          "files": {
            "file1": {
              "id": "file1",
              "mimeType": "image/png",
              "dataURL": "data:image/png;base64,AAAA",
              "created": 123
            }
          }
        }
    """.trimIndent()

    @Test
    fun loadAndSaveWithoutEditsIsLossless() {
        val doc = ExcalidrawDocument.parse(sample)
        val reparsed = Json.parseToJsonElement(doc.serialize()).jsonObject
        val original = Json.parseToJsonElement(sample).jsonObject
        assertEquals(original, reparsed)
    }

    @Test
    fun editsPreserveUnknownFieldsAppStateFilesAndBindings() {
        val doc = ExcalidrawDocument.parse(sample)
        val moved = doc.moveElement("rect1", 99f, 77f)
        val parsed = Json.parseToJsonElement(moved.serialize()).jsonObject
        assertEquals("""{"keep":true}""", parsed["customRootField"].toString())
        assertEquals("#fafafa", parsed["appState"]!!.jsonObject["viewBackgroundColor"]!!.jsonPrimitive.content)
        assertEquals("7", parsed["appState"]!!.jsonObject["customAppState"]!!.jsonPrimitive.content)
        assertEquals("data:image/png;base64,AAAA", parsed["files"]!!.jsonObject["file1"]!!.jsonObject["dataURL"]!!.jsonPrimitive.content)
        val rect = parsed["elements"]!!.jsonArray[0].jsonObject
        assertEquals(99f, rect["x"]!!.jsonPrimitive.float)
        assertEquals("""["preserve","me"]""", rect["customElementField"].toString())
        assertNotNull(rect["boundElements"])
        assertTrue((rect["version"]!!.jsonPrimitive.content.toInt()) > 3)
    }

    @Test
    fun createAddEditDeleteElementsAndSerializeV2() {
        val doc = ExcalidrawDocument.empty()
        val rect = ExcalidrawDocument.newRectangle(10f, 10f, 120f, 60f)
        val ellipse = ExcalidrawDocument.newEllipse(200f, 10f, 60f, 60f)
        val diamond = ExcalidrawDocument.newDiamond(300f, 10f, 60f, 60f)
        val line = ExcalidrawDocument.newLine(10f, 100f, listOf(ExcalidrawPoint(0f, 0f), ExcalidrawPoint(100f, 20f)))
        val arrow = ExcalidrawDocument.newArrow(10f, 150f, listOf(ExcalidrawPoint(0f, 0f), ExcalidrawPoint(80f, 40f)))
        val pen = ExcalidrawDocument.newFreedraw(30f, 200f, listOf(ExcalidrawPoint(0f, 0f), ExcalidrawPoint(5f, 5f), ExcalidrawPoint(10f, 0f)))
        val text = ExcalidrawDocument.newText(50f, 50f, "メモ")
        val added = doc.addElements(listOf(rect, ellipse, diamond, line, arrow, pen, text))
        assertEquals(7, added.renderableElements.size)

        val styled = added.updateStyle(rect.id, strokeColor = "#2E5BFF", strokeWidth = 4f)
        assertEquals("#2E5BFF", styled.elementById(rect.id)!!.strokeColor)
        assertEquals(4f, styled.elementById(rect.id)!!.strokeWidth)

        val deleted = styled.deleteElement(ellipse.id)
        assertTrue(deleted.elementById(ellipse.id)!!.isDeleted)
        assertEquals(6, deleted.renderableElements.size)
        assertFalse(deleted.elementById(rect.id)!!.isDeleted)

        val reparsed = ExcalidrawDocument.parse(deleted.serialize())
        val root = Json.parseToJsonElement(reparsed.serialize()).jsonObject as JsonObject
        assertEquals("excalidraw", root["type"]!!.jsonPrimitive.content)
        assertEquals("2", root["version"]!!.jsonPrimitive.content)
        assertEquals(7, root["elements"]!!.jsonArray.size)
        assertTrue(root["appState"] is JsonObject)
        assertTrue(root["files"] is JsonObject)
    }
}
