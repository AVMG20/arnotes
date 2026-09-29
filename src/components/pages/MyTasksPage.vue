<script setup lang="ts">
// "My tasks" was folded into the Inbox (Assigned / Mentioned / Created tabs live there).
// Kept as a thin wrapper so `#/my-tasks` keeps working until routing redirects it.
import InboxPage from './InboxPage.vue'
</script>

<template>
  <InboxPage tab="assigned" />
</template>
