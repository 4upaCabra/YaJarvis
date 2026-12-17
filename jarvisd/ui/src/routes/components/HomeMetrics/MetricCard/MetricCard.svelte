<script>
  import { sparkPaths } from "../metrics.js";

  let { metric } = $props();
  let paths = $derived(sparkPaths(metric.series, 160, 46));
</script>

<div class="kpi" id={"k-" + metric.id}>
  <span class="label">{metric.label}</span>
  <div class="value">
    <b>{metric.value ?? "—"}</b>
    {#if metric.value != null}
      <span>{#if metric.total}<span class="detail">из {metric.total}&nbsp;</span>{/if}{metric.unit}</span>
    {/if}
  </div>
  {#if paths}
    <svg class="spark" viewBox="0 0 160 46" preserveAspectRatio="none" aria-hidden="true">
      <path class="a" d={paths.area}></path>
      <path class="l" d={paths.line}></path>
    </svg>
  {/if}
</div>

<style>
  .kpi {container-type:inline-size}
  .label {display:block;white-space:nowrap}
  @container (max-width: 124px) {
    .detail {display:none}
  }
</style>
