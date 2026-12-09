<script setup vapor lang="ts">
import type { IconNode } from 'lucide';

// An icon from Lucide (lucide.dev), Phyle's icon set, drawn in the text's
// colour: 16px, or 40px for a grid card's, and filled in that colour too
// when asked, as a set star is. Each icon is a list of SVG shapes; the
// template names every shape Lucide uses, so the shapes are made as SVG
// elements.
withDefaults(defineProps<{ icon: IconNode; size?: 'md' | 'lg'; filled?: boolean }>(), { size: 'md', filled: false });
</script>

<template>
  <svg
    class="shrink-0"
    :class="size === 'lg' ? 'size-10' : 'size-4'"
    viewBox="0 0 24 24"
    :fill="filled ? 'currentColor' : 'none'"
    stroke="currentColor"
    :stroke-width="size === 'lg' ? 1.5 : 1.75"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    <template
      v-for="([shape, attributes], index) in icon"
      :key="index"
    >
      <path
        v-if="shape === 'path'"
        v-bind="attributes"
      />
      <rect
        v-else-if="shape === 'rect'"
        v-bind="attributes"
      />
      <circle
        v-else-if="shape === 'circle'"
        v-bind="attributes"
      />
      <line
        v-else-if="shape === 'line'"
        v-bind="attributes"
      />
      <ellipse
        v-else-if="shape === 'ellipse'"
        v-bind="attributes"
      />
      <polyline
        v-else-if="shape === 'polyline'"
        v-bind="attributes"
      />
      <polygon
        v-else-if="shape === 'polygon'"
        v-bind="attributes"
      />
    </template>
  </svg>
</template>
