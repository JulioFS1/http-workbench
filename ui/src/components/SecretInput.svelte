<!-- Campo de segredo mascarado com opção de exibir. -->
<script lang="ts">
  let { value = $bindable(), placeholder = "", oninput }: { value: string; placeholder?: string; oninput?: () => void } = $props();
  let show = $state(false);
</script>

<span class="secret">
  <input class="mono" type={show ? "text" : "password"} bind:value {placeholder} oninput={() => oninput?.()} autocomplete="off" spellcheck="false" />
  <button class="icon" type="button" onclick={() => (show = !show)} title={show ? "Ocultar" : "Mostrar"}>{show ? "🙈" : "👁"}</button>
</span>
