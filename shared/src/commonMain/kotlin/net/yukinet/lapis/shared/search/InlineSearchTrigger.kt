package net.yukinet.lapis.shared.search

/**
 * Determines whether the inline `+` search should fire at the current cursor.
 *
 * Rules (docs/02-ui-and-ux.md):
 * - Only fires when `+` is typed at the beginning of a line or right after whitespace.
 * - `1+2`, `C++` and URLs do not trigger.
 * - `++` disables the candidate popup and keeps a literal plus.
 */
data class InlineSearchTriggerState(
    val active: Boolean,
    val query: String = "",
    val triggerIndex: Int = -1,
    val endIndex: Int = -1,
)

object InlineSearchTrigger {
    fun evaluate(text: String, cursorIndex: Int): InlineSearchTriggerState {
        if (cursorIndex <= 0 || cursorIndex > text.length) return Inactive
        val prefix = text.substring(0, cursorIndex)

        // Find the latest '+' before the cursor that starts a line or follows whitespace.
        var trigger = -1
        var i = prefix.length - 1
        while (i >= 0) {
            val ch = prefix[i]
            if (ch == '+' && isTriggerablePosition(prefix, i)) {
                trigger = i
                break
            }
            // A query cannot span whitespace or a line break.
            if (ch.isWhitespace()) break
            i--
        }
        if (trigger < 0) return Inactive
        // Prefix position must be start of text, start of line, or whitespace.
        if (!isTriggerablePosition(prefix, trigger)) return Inactive

        val query = prefix.substring(trigger + 1)
        if (query.startsWith("+")) return Inactive
        if (query.any { it.isWhitespace() }) return Inactive
        return InlineSearchTriggerState(
            active = true,
            query = query,
            triggerIndex = trigger,
            endIndex = cursorIndex,
        )
    }

    /**
     * Applies the selected candidate text to the editor buffer, replacing the
     * active `+query` token. Returns the new text and cursor position.
     */
    fun applySelection(
        text: String,
        state: InlineSearchTriggerState,
        replacement: String,
    ): Pair<String, Int> {
        if (!state.active || state.triggerIndex < 0 || state.endIndex < state.triggerIndex) {
            return text to state.endIndex.coerceIn(0, text.length)
        }
        val start = state.triggerIndex
        val end = state.endIndex.coerceAtMost(text.length)
        val newText = text.substring(0, start) + replacement + text.substring(end)
        return newText to (start + replacement.length)
    }

    private fun isTriggerablePosition(text: String, index: Int): Boolean {
        if (index == 0) return true
        val before = text[index - 1]
        if (before == '+' ) {
            // "++" is the escape sequence; never trigger on the second plus.
            return false
        }
        return before.isWhitespace()
    }

    private val Inactive = InlineSearchTriggerState(active = false)
}
