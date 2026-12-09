<script setup vapor lang="ts">
import { computed, ref, watch } from 'vue';
import { textLanguage } from '@/model/previewKind';

const props = defineProps<{
  text: string;
  /** The file's name, which picks the highlighting language. */
  name: string;
  /** Whether the file goes on past the text shown. */
  truncated: boolean;
  /** The most characters highlighted; a longer text shows plain. */
  highlightLimit: number;
}>();

/** The highlighted HTML, once highlight.js has done it; null shows the plain text. */
const highlighted = ref<string | null>(null);
let run = 0;

watch(
  () => [props.text, props.name] as const,
  async ([text, name]) => {
    highlighted.value = null;
    const language = textLanguage(name);
    const mine = ++run;
    if (language === null || text.length > props.highlightLimit) {
      return;
    }
    // highlight.js is loaded the first time a text is highlighted, as its own chunk.
    const { default: hljs } = await import('highlight.js');
    if (mine !== run || !hljs.getLanguage(language)) {
      return;
    }
    // highlight.js escapes the text it's given, so its HTML holds only its own spans.
    highlighted.value = hljs.highlight(text, { language, ignoreIllegals: true }).value;
  },
  { immediate: true },
);

const plain = computed(() => props.text);
</script>

<template>
  <div class="flex min-h-0 flex-col">
    <!-- eslint-disable vue/no-v-html -- highlight.js output: the file's text, escaped, inside its own spans -->
    <pre
      v-if="highlighted !== null"
      data-code
      class="min-h-0 flex-1 overflow-auto p-3 font-mono text-xs text-fg"
      v-html="highlighted"
    />
    <!-- eslint-enable vue/no-v-html -->
    <pre
      v-else
      class="min-h-0 flex-1 overflow-auto p-3 font-mono text-xs whitespace-pre-wrap text-fg"
    >{{ plain }}</pre>
    <p
      v-if="truncated"
      class="shrink-0 border-t border-line px-3 py-1 text-xs text-fg-faint"
    >
      Only the start of the file is shown.
    </p>
  </div>
</template>

<style scoped>
/* highlight.js's token classes in the palette's colours, with no red or orange. */
[data-code] :deep(.hljs-comment),
[data-code] :deep(.hljs-quote) {
  color: var(--palette-fg-faint);
  font-style: italic;
}
[data-code] :deep(.hljs-keyword),
[data-code] :deep(.hljs-selector-tag),
[data-code] :deep(.hljs-literal),
[data-code] :deep(.hljs-section),
[data-code] :deep(.hljs-link) {
  color: var(--palette-info);
}
[data-code] :deep(.hljs-string),
[data-code] :deep(.hljs-regexp),
[data-code] :deep(.hljs-addition),
[data-code] :deep(.hljs-symbol) {
  color: var(--palette-success);
}
[data-code] :deep(.hljs-number),
[data-code] :deep(.hljs-variable.constant_),
[data-code] :deep(.hljs-bullet) {
  color: var(--palette-tag-purple);
}
[data-code] :deep(.hljs-title),
[data-code] :deep(.hljs-title.function_),
[data-code] :deep(.hljs-type),
[data-code] :deep(.hljs-built_in),
[data-code] :deep(.hljs-name) {
  color: var(--palette-accent);
}
[data-code] :deep(.hljs-attr),
[data-code] :deep(.hljs-attribute),
[data-code] :deep(.hljs-meta),
[data-code] :deep(.hljs-selector-class),
[data-code] :deep(.hljs-selector-id) {
  color: var(--palette-warning);
}
[data-code] :deep(.hljs-deletion) {
  color: var(--palette-fg-muted);
  text-decoration: line-through;
}
[data-code] :deep(.hljs-emphasis) {
  font-style: italic;
}
[data-code] :deep(.hljs-strong) {
  font-weight: 600;
}
</style>
