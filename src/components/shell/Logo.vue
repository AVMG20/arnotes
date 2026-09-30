<script setup lang="ts">
withDefaults(defineProps<{ size?: number }>(), { size: 22 })
</script>

<template>
  <!-- Arnotes mark: orange (accent) hexagon, white A + slash (an A and a V side by side, slightly apart;
       reads as the N of notes too). Same drawing as the favicon in index.html. -->
  <svg :width="size" :height="size" viewBox="0 0 24 24" aria-hidden="true" class="shrink-0">
    <path d="M12 1.8 20.8 6.9v10.2L12 22.2 3.2 17.1V6.9z" fill="var(--primary)" stroke="var(--primary)" stroke-width="1.4" stroke-linejoin="round" />
    <path d="M5.9 15.8 8.4 8.2l4.2 7.6" fill="none" stroke="#fff" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" />
    <path d="M15.6 15.8l2.5-7.6" fill="none" stroke="#fff" stroke-width="2.1" stroke-linecap="round" />
  </svg>
</template>
