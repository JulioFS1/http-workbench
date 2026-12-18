<!-- Diálogo genérico (formulário ou confirmação). Erros do Rust aparecem aqui sem fechar. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { wb, type DialogSpec } from "../lib/state.svelte";
  import { errorText } from "../lib/api";

  let { spec }: { spec: DialogSpec } = $props();
  // O diálogo é recriado a cada novo `spec` ({#key} no App): o valor inicial basta.
  let values = $state<Record<string, string>>(untrack(() => Object.fromEntries(spec.fields.map((f) => [f.key, f.value]))));
  let error = $state<string | null>(null);
  let busy = $state(false);
  const visible = $derived(spec.fields.filter((f) => !f.showIf || f.showIf(values)));

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    error = null;
    try {
      await spec.run($state.snapshot(values));
      if (wb.dialog === spec) wb.dialog = null;
    } catch (err) {
      error = errorText(err);
    } finally {
      busy = false;
    }
  }
  const close = () => (wb.dialog = null);
</script>

<div class="modal-backdrop" role="presentation" onclick={close}></div>
<div class="modal small" role="dialog" aria-modal="true" aria-label={spec.title}>
<form class="dialog-form" onsubmit={submit}>
  <header>
    <h3>{spec.title}</h3>
    <button class="icon" type="button" onclick={close} title="Fechar">✕</button>
  </header>
  {#if spec.message}<p class="hint">{spec.message}</p>{/if}
  {#each visible as f, i (f.key)}
    <label class="field">{f.label}
      {#if f.kind === "select"}
        <select bind:value={values[f.key]}>
          {#each f.options ?? [] as o (o.value)}<option value={o.value}>{o.label}</option>{/each}
        </select>
      {:else if f.kind === "textarea"}
        <textarea bind:value={values[f.key]} placeholder={f.placeholder} rows="3"></textarea>
      {:else}
        <!-- svelte-ignore a11y_autofocus -->
        <input bind:value={values[f.key]} placeholder={f.placeholder} autofocus={i === 0} spellcheck="false" />
      {/if}
    </label>
  {/each}
  {#if error}<p class="err">{error}</p>{/if}
  <div class="toolbar end">
    <button type="button" onclick={close}>Cancelar</button>
    <button type="submit" class={spec.danger ? "danger" : "primary"} disabled={busy}>{spec.confirm}</button>
  </div>
</form>
</div>
