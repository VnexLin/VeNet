<script setup lang="ts">
// Download rate per exit over the last 60 s. One y-axis (bits/s), one line per
// exit, color fixed per exit (slot assigned on first sight). Hover shows a
// crosshair and the legend switches to the values at that moment.
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import uPlot from "uplot";
import "uplot/dist/uPlot.min.css";
import { useStatsStore } from "@/stores/stats";
import { formatRate } from "@/utils/format";

const stats = useStatsStore();
const el = ref<HTMLDivElement | null>(null);
const hoverIdx = ref<number | null>(null);
let chart: uPlot | null = null;
let ro: ResizeObserver | null = null;
let mo: MutationObserver | null = null;
let seriesKey = "";

const ids = computed(() => [...stats.history.down.keys()]);

function cssVar(name: string): string {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}

function colorVar(id: string): string {
  if (id === "direct") return "--series-other";
  const slot = stats.slotOf(id);
  return slot < 4 ? `--series-${slot + 1}` : "--series-other";
}

const legend = computed(() => {
  const h = stats.history;
  const idx = hoverIdx.value ?? h.t.length - 1;
  return ids.value.map((id) => ({
    id,
    name: h.names.get(id) ?? id,
    color: `var(${colorVar(id)})`,
    value: h.down.get(id)?.[idx] ?? null,
  }));
});

const hoverTime = computed(() => {
  if (hoverIdx.value === null) return null;
  const t = stats.history.t[hoverIdx.value];
  return t ? new Date(t * 1000).toLocaleTimeString() : null;
});

function data(): uPlot.AlignedData {
  const h = stats.history;
  // Copies: the store mutates its arrays in place, uPlot needs fresh ones to rescale.
  return [h.t.slice(), ...ids.value.map((id) => (h.down.get(id) ?? []).slice())] as uPlot.AlignedData;
}

function build() {
  if (!el.value) return;
  chart?.destroy();
  const axisColor = cssVar("--text-3");
  const grid = cssVar("--grid");
  const font = `11px ${cssVar("--font-sans")}`;
  const opts: uPlot.Options = {
    width: el.value.clientWidth || 600,
    height: 180,
    legend: { show: false },
    cursor: { drag: { x: false, y: false }, points: { size: 8 } },
    scales: { x: { time: true }, y: { range: (_u, _min, max) => [0, Math.max(max * 1.15, 1e6)] } },
    axes: [
      { stroke: axisColor, grid: { show: false }, ticks: { show: false }, font, space: 60 },
      {
        stroke: axisColor,
        grid: { stroke: grid, width: 1 },
        ticks: { show: false },
        font,
        size: 64,
        values: (_u, splits) => splits.map((v) => formatRate(v)),
      },
    ],
    series: [
      {},
      ...ids.value.map((id) => ({
        label: stats.history.names.get(id) ?? id,
        stroke: cssVar(colorVar(id)),
        width: 2,
        points: { show: false },
        spanGaps: false,
      })),
    ],
    hooks: {
      setCursor: [
        (u) => {
          hoverIdx.value = u.cursor.idx ?? null;
        },
      ],
    },
  };
  chart = new uPlot(opts, data(), el.value);
  seriesKey = ids.value.join("|");
}

watch(
  () => stats.history,
  () => {
    if (!chart || ids.value.join("|") !== seriesKey) build();
    else chart.setData(data());
  },
);

onMounted(() => {
  build();
  ro = new ResizeObserver(() => {
    if (chart && el.value) chart.setSize({ width: el.value.clientWidth, height: 180 });
  });
  if (el.value) ro.observe(el.value);
  // Theme switch: canvas colors are resolved at build time, so rebuild.
  mo = new MutationObserver(() => build());
  mo.observe(document.documentElement, { attributes: true, attributeFilter: ["class"] });
});

onBeforeUnmount(() => {
  ro?.disconnect();
  mo?.disconnect();
  chart?.destroy();
  chart = null;
});
</script>

<template>
  <div class="rate-chart">
    <div class="legend">
      <span v-for="s in legend" :key="s.id" class="item">
        <span class="swatch" :style="{ background: s.color }" />
        <span class="name">{{ s.name }}</span>
        <span class="value">{{ s.value === null ? "—" : formatRate(s.value) }}</span>
      </span>
      <span v-if="hoverTime" class="time muted">{{ hoverTime }}</span>
    </div>
    <div ref="el" class="plot" @mouseleave="hoverIdx = null" />
  </div>
</template>

<style scoped>
.legend {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 18px;
  min-height: 22px;
  margin-bottom: 6px;
  font-size: 12.5px;
}
.item {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}
.swatch {
  width: 12px;
  height: 3px;
  border-radius: 2px;
}
.name {
  color: var(--text-2);
}
.value {
  color: var(--text);
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
.time {
  margin-left: auto;
  font-size: 12px;
}
.plot {
  width: 100%;
}
.plot :deep(.u-cursor-x),
.plot :deep(.u-cursor-y) {
  border-color: var(--text-3) !important;
}
.plot :deep(.u-cursor-y) {
  display: none;
}
</style>
