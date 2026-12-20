package net.yukinet.lapis.shared.search

import net.yukinet.lapis.shared.model.NodeType
import net.yukinet.lapis.shared.model.SearchFilter
import net.yukinet.lapis.shared.model.SearchHit

data class IndexedDocument(
    val path: String,
    val name: String,
    val type: NodeType,
    val content: String = "",
    val title: String = "",
) {
    val searchableText: String
        get() = buildString {
            append(name)
            append(' ')
            if (title.isNotBlank()) {
                append(title)
                append(' ')
            }
            append(path)
            if (content.isNotBlank()) {
                append(' ')
                append(content)
            }
        }.lowercase()
}

/**
 * In-memory inverted index backed by character N-grams (1/2/3) so that
 * Japanese partial matches and short queries work without word segmentation.
 */
class VaultSearchIndex {
    private val docs = LinkedHashMap<String, IndexedDocument>()
    private val docGrams = HashMap<String, Set<String>>()
    private val postings = HashMap<String, MutableSet<String>>()

    fun clear() {
        docs.clear()
        docGrams.clear()
        postings.clear()
    }

    fun put(document: IndexedDocument) {
        remove(document.path)
        docs[document.path] = document
        val grams = gramsOf(document.searchableText)
        docGrams[document.path] = grams
        for (gram in grams) {
            postings.getOrPut(gram) { LinkedHashSet() }.add(document.path)
        }
    }

    fun remove(path: String) {
        docs.remove(path) ?: return
        val old = docGrams.remove(path) ?: return
        for (gram in old) {
            val set = postings[gram] ?: continue
            set.remove(path)
            if (set.isEmpty()) postings.remove(gram)
        }
    }

    fun size(): Int = docs.size

    fun search(
        query: String,
        typeFilter: SearchFilter = SearchFilter.ALL,
        pathPrefix: String? = null,
        limit: Int = 100,
    ): List<SearchHit> {
        val trimmed = query.trim()
        val normalizedQuery = trimmed.lowercase()
        val normalizedPrefix = pathPrefix?.trim()?.takeIf { it.isNotEmpty() }?.let { prefix ->
            if (prefix.startsWith("/")) prefix.lowercase() else "/${prefix.lowercase()}"
        }

        val terms = normalizedQuery.split(Regex("\\s+")).filter { it.isNotEmpty() }
        val candidates: Collection<IndexedDocument> = if (terms.isEmpty()) {
            docs.values
        } else {
            val docIds = LinkedHashSet<String>()
            var first = true
            for (term in terms) {
                val matching = lookupTerm(term)
                if (first) {
                    docIds.addAll(matching)
                    first = false
                } else {
                    docIds.retainAll(matching)
                }
                if (docIds.isEmpty()) break
            }
            docIds.mapNotNull { docs[it] }
        }

        val hits = ArrayList<SearchHit>()
        for (doc in candidates) {
            if (!typeFilter.accepts(doc.type) && doc.type != NodeType.FOLDER) continue
            if (typeFilter != SearchFilter.ALL && doc.type == NodeType.FOLDER) continue
            if (normalizedPrefix != null && !doc.path.lowercase().startsWith(normalizedPrefix)) continue
            val haystack = doc.searchableText
            if (terms.isNotEmpty() && terms.any { !haystack.contains(it) }) continue

            val score = scoreOf(doc, terms)
            val snippet = snippetOf(doc, terms.firstOrNull().orEmpty())
            hits.add(
                SearchHit(
                    nodeId = doc.path,
                    name = doc.name,
                    path = doc.path,
                    type = doc.type,
                    snippet = snippet,
                    score = score,
                ),
            )
        }

        return hits.sortedWith(
            compareByDescending<SearchHit> { it.score }
                .thenBy { it.path.lowercase() },
        ).take(limit)
    }

    private fun lookupTerm(term: String): Set<String> {
        val termGrams = gramsOf(term)
        if (termGrams.isEmpty()) return emptySet()
        // Prefer longer grams for selectivity, but keep 1/2 grams for short Japanese queries.
        val ordered = termGrams.sortedByDescending { it.length }
        var result: MutableSet<String>? = null
        for (gram in ordered) {
            val found = postings[gram]
            if (found == null) return emptySet()
            if (result == null) {
                result = LinkedHashSet(found)
            } else {
                result.retainAll(found)
            }
            if (result.isEmpty()) return emptySet()
        }
        return result ?: emptySet()
    }

    private fun scoreOf(doc: IndexedDocument, terms: List<String>): Int {
        var score = 0
        val nameLower = doc.name.lowercase()
        val titleLower = doc.title.lowercase()
        val pathLower = doc.path.lowercase()
        val contentLower = doc.content.lowercase()
        if (terms.isEmpty()) return 1
        for (term in terms) {
            score += when {
                nameLower == term -> 120
                nameLower.startsWith(term) -> 90
                nameLower.contains(term) -> 70
                titleLower.contains(term) -> 60
                pathLower.contains(term) -> 45
                else -> 0
            }
            val firstIndex = contentLower.indexOf(term)
            if (firstIndex >= 0) {
                score += 25
                var count = 0
                var from = firstIndex
                while (from >= 0 && count < 8) {
                    count++
                    from = contentLower.indexOf(term, from + term.length.coerceAtLeast(1))
                }
                score += count * 3
            }
        }
        return score
    }

    private fun snippetOf(doc: IndexedDocument, term: String): String {
        val source = doc.content.ifBlank { doc.path }
        if (term.isEmpty()) return source.take(120).replace('\n', ' ')
        val lower = source.lowercase()
        val index = lower.indexOf(term)
        if (index < 0) return source.take(120).replace('\n', ' ')
        val start = (index - 32).coerceAtLeast(0)
        val end = (index + term.length + 64).coerceAtMost(source.length)
        val prefix = if (start > 0) "…" else ""
        val suffix = if (end < source.length) "…" else ""
        return prefix + source.substring(start, end).replace('\n', ' ') + suffix
    }

    companion object {
        private fun gramsOf(text: String): Set<String> {
            if (text.isEmpty()) return emptySet()
            val result = HashSet<String>()
            for (ch in text) {
                if (!ch.isWhitespace()) result.add(ch.toString())
            }
            for (i in 0 until text.length - 1) {
                val gram = text.substring(i, i + 2)
                if (!gram.all { it.isWhitespace() }) result.add(gram)
            }
            for (i in 0 until text.length - 2) {
                val gram = text.substring(i, i + 3)
                if (!gram.all { it.isWhitespace() }) result.add(gram)
            }
            return result
        }
    }
}
