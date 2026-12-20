package net.yukinet.lapis.shared.crdt

/**
 * Apply a full-text replacement to a yrs text as a minimal diff
 * (common prefix/suffix trim), preserving CRDT merge semantics.
 *
 * Note: indices are UTF-16 code units on both sides (yrs docs use
 * OffsetKind.Utf16, see crdt-bridge), matching Kotlin String indices
 * exactly, including surrogate pairs (emoji).
 */
fun applyTextDiff(doc: YrsDoc, textName: String, old: String, new: String) {
    if (old == new) return
    var prefix = 0
    val maxPrefix = minOf(old.length, new.length)
    while (prefix < maxPrefix && old[prefix] == new[prefix]) prefix++
    var suffix = 0
    val maxSuffix = minOf(old.length - prefix, new.length - prefix)
    while (suffix < maxSuffix && old[old.length - 1 - suffix] == new[new.length - 1 - suffix]) suffix++
    val removedLen = old.length - prefix - suffix
    if (removedLen > 0) doc.delete(textName, prefix, removedLen)
    val inserted = new.substring(prefix, new.length - suffix)
    if (inserted.isNotEmpty()) doc.insert(textName, prefix, inserted)
}
