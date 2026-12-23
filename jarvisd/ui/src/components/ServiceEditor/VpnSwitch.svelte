<script>
  let { id, state, label = "Через VPN", describe = true, action } = $props();
  let checked = $derived(Boolean(state.vpn?.[id]));
</script>

{#snippet toggle()}
  <label class="sw vpn-sw">
    <span class="lbl">{label}</span>
    <input type="checkbox" role="switch" data-vpn={id} {checked} onchange={action}>
    <span class="tr"></span>
  </label>
{/snippet}

{#if describe}
  <div class="cn-vpn">
    {@render toggle()}
    <small class="muted">{state.vless?.plugin_removed ? "напрямую: плагин VPN удалён" : !state.vless?.set ? "Сначала добавьте VPN в разделе «Сеть → VPN»" : checked ? "идёт через ваш VPN" : "напрямую, без VPN"}</small>
  </div>
{:else}
  {@render toggle()}
{/if}

<style>
  .vpn-sw { width: 100%; justify-content: space-between; min-height: 36px; gap: 12px; }
  .vpn-sw .lbl { font-weight: 500; color: var(--fg); }
</style>
