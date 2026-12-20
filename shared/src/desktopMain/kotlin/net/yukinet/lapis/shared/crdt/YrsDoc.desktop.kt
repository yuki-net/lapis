package net.yukinet.lapis.shared.crdt

actual class YrsDoc actual constructor() : AutoCloseable {
    private var handle: Long = nativeNew()

    actual fun getText(name: String): String =
        nativeGetText(handle, name.encodeToByteArray())?.decodeToString()
            ?: throw IllegalStateException("crdt native getText failed")

    actual fun insert(name: String, index: Int, content: String) =
        nativeInsert(handle, name.encodeToByteArray(), index, content.encodeToByteArray())

    actual fun delete(name: String, index: Int, len: Int) =
        nativeDelete(handle, name.encodeToByteArray(), index, len)

    actual fun encodeStateVector(): ByteArray =
        nativeEncodeStateVector(handle)
            ?: throw IllegalStateException("crdt native encodeStateVector failed")

    actual fun encodeUpdate(stateVector: ByteArray): ByteArray =
        nativeEncodeUpdate(handle, stateVector)
            ?: throw IllegalArgumentException("invalid state vector")

    actual fun applyUpdate(update: ByteArray) {
        if (!nativeApplyUpdate(handle, update)) {
            throw IllegalArgumentException("invalid CRDT update")
        }
    }

    actual override fun close() {
        if (handle != 0L) {
            nativeFree(handle)
            handle = 0L
        }
    }

    // Strings cross JNI as UTF-8 byte arrays: JNI JString uses Modified
    // UTF-8, which is not valid UTF-8 for surrogate pairs (emoji) and used
    // to panic the native bridge. See crdt-bridge/src/lib.rs.
    private external fun nativeNew(): Long
    private external fun nativeFree(handle: Long)
    private external fun nativeGetText(handle: Long, name: ByteArray): ByteArray?
    private external fun nativeInsert(handle: Long, name: ByteArray, index: Int, content: ByteArray)
    private external fun nativeDelete(handle: Long, name: ByteArray, index: Int, len: Int)
    private external fun nativeEncodeStateVector(handle: Long): ByteArray?
    private external fun nativeEncodeUpdate(handle: Long, stateVector: ByteArray): ByteArray?
    private external fun nativeApplyUpdate(handle: Long, update: ByteArray): Boolean

    companion object {
        init {
            val explicit = System.getProperty("lapis.crdt.path")
            if (explicit != null) {
                System.load(explicit)
            } else {
                System.loadLibrary("lapis_crdt")
            }
        }
    }
}
