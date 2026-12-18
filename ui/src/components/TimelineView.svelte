<script lang="ts">
  // Linha do tempo em cascata: cada etapa medida pelo motor vira uma barra
  // posicionada no tempo total da execução.
  import { formatMs } from "../lib/format";
  import type { ResponseView } from "../lib/bindings/ResponseView";

  let { response }: { response: ResponseView } = $props();

  type Step = { label: string; start: number; end: number; redirect?: boolean };

  const steps = $derived.by(() => {
    const ev = response.timeline.events;
    const out: Step[] = [];
    for (let i = 1; i < ev.length; i++) out.push({ label: ev[i]!.label, start: ev[i - 1]!.at_ms, end: ev[i]!.at_ms });
    for (const r of response.redirects) out.push({ label: `Redirecionamento ${r.status} → ${r.to}`, start: r.at_ms, end: r.at_ms, redirect: true });
    return out.sort((a, b) => a.start - b.start || a.end - b.end);
  });
  const total = $derived(Math.max(response.timeline.total_ms, ...steps.map((s) => s.end), 0.001));
</script>

<div class="timeline">
  <table>
    <tbody>
      {#each steps as s, i (i)}
        <tr>
          <td class="label">{s.label}</td>
          <td class="bar-cell">
            <div class="track">
              <div class="bar" class:redirect={s.redirect} style:left="{(s.start / total) * 100}%" style:width="{s.redirect ? 0 : Math.max(((s.end - s.start) / total) * 100, 0.3)}%"></div>
            </div>
          </td>
          <td class="num">{s.redirect ? `em ${formatMs(s.start)}` : formatMs(s.end - s.start)}</td>
        </tr>
      {/each}
      <tr class="total"><td class="label">Total</td><td></td><td class="num">{formatMs(response.timeline.total_ms)}</td></tr>
    </tbody>
  </table>
  <p class="hint">
    Cada barra vai do evento anterior até o evento indicado. O motor (reqwest/hyper) não expõe os tempos de DNS, conexão TCP e
    handshake TLS separadamente; eles estão somados em "Status e headers recebidos".
  </p>
</div>

<style>
  table { width: 100%; border-collapse: collapse; }
  td { padding: 5px 8px; border-bottom: 1px solid var(--border); }
  .label { width: 34%; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 320px; }
  .num { width: 90px; text-align: right; font-variant-numeric: tabular-nums; white-space: nowrap; }
  .track { position: relative; height: 12px; background: var(--panel-2); border-radius: 3px; }
  .bar { position: absolute; top: 0; bottom: 0; background: var(--accent-2); border-radius: 3px; }
  .bar.redirect { width: 2px !important; background: var(--redirect); }
  tr.total td { font-weight: 600; border-bottom: none; }
</style>
