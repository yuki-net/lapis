package net.yukinet.lapis.shared.crdt

/**
 * Yjs-compatible sync message framing (binary WebSocket frames).
 *
 * Message layout: [msgType: u8][syncType: u8][varUint length][payload]
 * - msgType 0 = sync, 1 = awareness
 * - syncType 0 = SyncStep1 (state vector), 1 = SyncStep2 (update), 2 = Update
 *
 * Payloads are yrs update v1 / state vector v1 bytes, identical to what
 * yjs produces, so a Phase 4 web client can speak this protocol directly.
 */
object SyncProtocol {
    const val MSG_SYNC = 0
    const val SYNC_STEP_1 = 0
    const val SYNC_STEP_2 = 1
    const val SYNC_UPDATE = 2

    sealed class Message {
        data class Step1(val stateVector: ByteArray) : Message()
        data class Step2(val update: ByteArray) : Message()
        data class Update(val update: ByteArray) : Message()
    }

    fun encodeVarUint(value: Int): ByteArray {
        var v = value
        val out = ArrayList<Byte>()
        while (v > 0x7F) {
            out.add(((v and 0x7F) or 0x80).toByte())
            v = v ushr 7
        }
        out.add(v.toByte())
        return out.toByteArray()
    }

    fun decodeVarUint(data: ByteArray, offset: Int): Pair<Int, Int> {
        var result = 0
        var shift = 0
        var index = offset
        while (index < data.size) {
            val b = data[index].toInt() and 0xFF
            result = result or ((b and 0x7F) shl shift)
            index++
            if (b and 0x80 == 0) return result to (index - offset)
            shift += 7
            check(shift < 35) { "varUint too long" }
        }
        throw IllegalArgumentException("truncated varUint")
    }

    private fun frame(syncType: Int, payload: ByteArray): ByteArray {
        val len = encodeVarUint(payload.size)
        return byteArrayOf(MSG_SYNC.toByte(), syncType.toByte()) + len + payload
    }

    fun syncStep1(stateVector: ByteArray): ByteArray = frame(SYNC_STEP_1, stateVector)

    fun syncStep2(update: ByteArray): ByteArray = frame(SYNC_STEP_2, update)

    fun update(update: ByteArray): ByteArray = frame(SYNC_UPDATE, update)

    fun parse(data: ByteArray): Message {
        require(data.size >= 2) { "message too short" }
        require(data[0].toInt() == MSG_SYNC) { "unsupported message type: ${data[0]}" }
        val (len, lenBytes) = decodeVarUint(data, 2)
        val payload = data.copyOfRange(2 + lenBytes, 2 + lenBytes + len)
        require(payload.size == len) { "truncated payload" }
        return when (data[1].toInt()) {
            SYNC_STEP_1 -> Message.Step1(payload)
            SYNC_STEP_2 -> Message.Step2(payload)
            SYNC_UPDATE -> Message.Update(payload)
            else -> throw IllegalArgumentException("unknown sync type: ${data[1]}")
        }
    }
}
