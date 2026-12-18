<!-- Tabela editável de pares nome/valor com ativação individual. -->
<script lang="ts" generics="Row extends { name: string; enabled: boolean }">
  type Props = {
    rows: Row[];
    getValue: (row: Row) => string;
    setValue: (row: Row, value: string) => void;
    create: () => Row;
    onchange?: () => void;
    suggestions?: string[];
    isSecret?: (row: Row) => boolean;
    namePlaceholder?: string;
    valuePlaceholder?: (row: Row) => string;
  };
  let {
    rows = $bindable(),
    getValue,
    setValue,
    create,
    onchange,
    suggestions = [],
    isSecret = () => false,
    namePlaceholder = "Nome",
    valuePlaceholder = () => "Valor",
  }: Props = $props();

  const listId = `kv-${Math.random().toString(36).slice(2)}`;
  let revealed = $state(new Set<number>());

  function changed() {
    onchange?.();
  }
  function add() {
    rows.push(create());
    changed();
  }
  function remove(i: number) {
    rows.splice(i, 1);
    changed();
  }
  function toggleReveal(i: number) {
    const next = new Set(revealed);
    if (next.has(i)) next.delete(i);
    else next.add(i);
    revealed = next;
  }
</script>

<table class="kv">
  <thead>
    <tr><th class="on" title="Ativo"></th><th>{namePlaceholder}</th><th>Valor</th><th class="act"></th></tr>
  </thead>
  <tbody>
    {#each rows as row, i (i)}
      <tr class:off={!row.enabled}>
        <td class="on"><input type="checkbox" bind:checked={row.enabled} onchange={changed} title="Ativar/desativar sem excluir" /></td>
        <td>
          <input class="mono" bind:value={row.name} oninput={changed} placeholder={namePlaceholder} list={suggestions.length ? listId : undefined} spellcheck="false" />
        </td>
        <td class="value">
          <input
            class="mono"
            type={isSecret(row) && !revealed.has(i) ? "password" : "text"}
            value={getValue(row)}
            oninput={(e) => { setValue(row, e.currentTarget.value); changed(); }}
            placeholder={valuePlaceholder(row)}
            spellcheck="false"
          />
          {#if isSecret(row)}
            <button class="icon" type="button" onclick={() => toggleReveal(i)} title={revealed.has(i) ? "Ocultar" : "Mostrar"}>{revealed.has(i) ? "🙈" : "👁"}</button>
          {/if}
        </td>
        <td class="act"><button class="icon" type="button" onclick={() => remove(i)} title="Remover">✕</button></td>
      </tr>
    {/each}
  </tbody>
</table>
<button class="link" type="button" onclick={add}>+ Adicionar</button>
{#if suggestions.length}
  <datalist id={listId}>
    {#each suggestions as s (s)}<option value={s}></option>{/each}
  </datalist>
{/if}
