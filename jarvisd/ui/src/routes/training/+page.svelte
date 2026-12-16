<script>
  // Обучение переехало на страницу плагина «Обучение слова».
  import { goto } from "$app/navigation";
  import { onMount } from "svelte";

  onMount(() => { void goto("/plugins/training", { replaceState: true }); });
</script>
