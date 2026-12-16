<script>
  import { page } from "$app/state";
  import Plugins from "../components/Plugins.svelte";
</script>

{#key page.params.plugin}
  <Plugins id={page.params.plugin} />
{/key}
