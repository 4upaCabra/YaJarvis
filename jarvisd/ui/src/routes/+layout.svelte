<script>
  import App from "#components/App.svelte";
  import "../app.css";
  import "../interface.css";
  import "../preferences.css";

  let { children } = $props();
</script>

<App {children} />
