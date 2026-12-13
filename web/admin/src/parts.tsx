import type { ComponentChildren } from 'preact';
import type { AdminApiError } from './api';
import type { Health } from './format';

export function ErrorNote({ error }: { error: AdminApiError | null }) {
  if (!error) return null;
  if (error.status === 403) {
    return (
      <div class="note bad" role="alert">
        <strong>Not an admin.</strong> This key is not in the pool admin list. Ask the operator to add it to the admin keys setting.
      </div>
    );
  }
  if (error.status === 429) {
    return (
      <div class="note bad" role="alert">
        <strong>Too many failed attempts.</strong> Wait a minute and try again.
      </div>
    );
  }
  return (
    <div class="note bad" role="alert">
      <strong>Request failed.</strong> {error.message}
    </div>
  );
}

export function Meter({ loading }: { loading: boolean }) {
  return <p class="muted">{loading ? 'Waiting for the signer and the pool' : 'No data yet'}</p>;
}

export function Vital({ label, value, detail, state }: { label: string; value: ComponentChildren; detail?: ComponentChildren; state?: Health }) {
  return (
    <div class={`vital ${state ?? ''}`}>
      <div class="vital-label">{label}</div>
      <div class="vital-value">{value}</div>
      {detail ? <div class="vital-detail">{detail}</div> : null}
    </div>
  );
}

export function Table({ head, rows, empty }: { head: string[]; rows: ComponentChildren[][]; empty: string }) {
  if (rows.length === 0) return <p class="muted">{empty}</p>;
  return (
    <div class="table-wrap">
      <table>
        <thead>
          <tr>
            {head.map((h) => (
              <th key={h}>{h}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((cells, i) => (
            <tr key={i}>
              {cells.map((cell, j) => (
                <td key={j} data-label={head[j]}>
                  {cell}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
