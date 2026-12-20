package net.yukinet.lapis.shared.crdt

/**
 * yrs document handle. Wire format is yrs update v1 (Yjs-compatible),
 * so the Phase 4 web client (yjs) can interoperate.
 *
 * Native implementations live in crdt-bridge (Rust cdylib, JNI).
 */
expect class YrsDoc : AutoCloseable {
    constructor()

    fun getText(name: String): String
    fun insert(name: String, index: Int, content: String)
    fun delete(name: String, index: Int, len: Int)
    fun encodeStateVector(): ByteArray
    fun encodeUpdate(stateVector: ByteArray): ByteArray
    fun applyUpdate(update: ByteArray)
    override fun close()
}
