<script setup lang="ts">
withDefaults(defineProps<{ size?: number }>(), { size: 22 })
</script>

<template>
  <!-- Arnotes mark: orange (accent) tile, white "peak" (an A without its bar) with a dot. Same drawing as the favicon in index.html. -->
  <svg :width="size" :height="size" viewBox="0 0 24 24" aria-hidden="true" class="shrink-0">
    <rect width="24" height="24" rx="6" fill="var(--primary)" />
    <path d="M6.5 17.5 12 6.5l5.5 11" fill="none" stroke="#fff" stroke-width="2.8" stroke-linecap="round" stroke-linejoin="round" />
    <circle cx="12" cy="15" r="1.7" fill="#fff" />
  </svg>
</template>
