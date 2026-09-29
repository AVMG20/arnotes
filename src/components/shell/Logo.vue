<script setup lang="ts">
withDefaults(defineProps<{ size?: number }>(), { size: 22 })
</script>

<template>
  <svg :width="size" :height="size" viewBox="0 0 24 24" aria-hidden="true" class="shrink-0">
    <rect width="24" height="24" rx="6" fill="var(--primary)" />
    <path d="M7 6.5h10M7 12h6.5M7 6.5v11" stroke="#fff" stroke-width="2.6" stroke-linecap="round" />
    <circle cx="16.6" cy="16.6" r="1.9" fill="#fff" />
  </svg>
</template>
