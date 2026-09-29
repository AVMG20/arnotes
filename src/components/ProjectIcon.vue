<script setup lang="ts">
import { computed } from 'vue'
import {
  BookOpen, Box, Briefcase, Bug, Camera, ChartColumn, Cloud, Code, Coffee, Cpu, Database, Feather, Flag, Flame, Gem, Globe,
  Heart, Layers, Lightbulb, Map, Megaphone, Music, Package, Palette, PenTool, Rocket, Shield, ShoppingBag, Smartphone,
  Sparkles, Star, Target, Terminal, Trophy, Users, Zap,
} from '@lucide/vue'
import type { Project } from '@/lib/types'

// A project's glyph, drawn in the project colour on no background.
const PROJECT_ICON_COMPONENTS: Record<string, typeof Rocket> = {
  rocket: Rocket, layers: Layers, sparkles: Sparkles, smartphone: Smartphone, palette: Palette, globe: Globe, code: Code,
  megaphone: Megaphone, flag: Flag, box: Box, zap: Zap, target: Target, bug: Bug, 'book-open': BookOpen, briefcase: Briefcase,
  camera: Camera, chart: ChartColumn, cloud: Cloud, coffee: Coffee, cpu: Cpu, database: Database, feather: Feather, flame: Flame,
  gem: Gem, heart: Heart, lightbulb: Lightbulb, map: Map, music: Music, package: Package, pen: PenTool, shield: Shield,
  'shopping-bag': ShoppingBag, star: Star, terminal: Terminal, trophy: Trophy, users: Users,
}

const props = withDefaults(defineProps<{ project: Pick<Project, 'icon' | 'color'>; size?: number; muted?: boolean }>(), { size: 16 })
const icon = computed(() => PROJECT_ICON_COMPONENTS[props.project.icon] ?? Rocket)
</script>

<template>
  <component :is="icon" :size="size" :stroke-width="2" class="shrink-0" :class="muted ? 'text-muted-foreground' : ''" :color="muted ? undefined : project.color" aria-hidden="true" />
</template>
