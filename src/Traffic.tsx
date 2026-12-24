import { useState } from "react";
import { ArrowDown, ArrowUp } from "lucide-react";
import { bytes, type Snapshot } from "./bridge";

type Props = { state: Snapshot };

function Plot({ state, column }: Props & { column: 1 | 2 }) {
  const { history, stats } = state;
  const [age, inspect] = useState<number>();
  const download = column === 1;
  const title = download ? "Загрузка" : "Отдача";
  const total = download ? stats?.down : stats?.up;
  const peak = Math.max(0, ...history.map((p) => p[column]));
  const scale = Math.max(peak, 1);
  const x = (ms: number) => 600 - ms / 100;
  const y = (speed: number) => 100 - (speed / scale) * 100;
  const line = history
    .map((p, i) => {
      const gap = !i || history[i - 1][0] - p[0] > 2500;
      return (gap ? "M" : "L") + x(p[0]) + " " + y(p[column]);
    })
    .join(" ");
  const sample =
    age === undefined
      ? undefined
      : history.find((p) => Math.abs(p[0] - age) <= 600);
  const last = history.at(-1);
  return (
    <figure className="plot">
      <figcaption className="flex items-center gap-2">
        {download ? <ArrowDown size={16} /> : <ArrowUp size={16} />}
        <strong>{title}</strong>
        <small>За сеанс</small>
        <code>{total === undefined ? "—" : bytes(total)}</code>
        <code className="ml-auto">
          {sample
            ? Math.round(sample[0] / 1000) +
              " с назад · " +
              bytes(sample[column]) +
              "/с"
            : "Пик · " + bytes(peak) + "/с"}
        </code>
      </figcaption>
      <div className="plot-body">
        <div className="flex flex-col justify-between text-right mono">
          <span>{bytes(scale)}/с</span>
          <span>0</span>
        </div>
        <svg
          role="img"
          aria-label={
            title + " за последние 60 секунд, пик " + bytes(peak) + "/с"
          }
          viewBox="0 0 600 100"
          preserveAspectRatio="none"
          onPointerLeave={() => inspect(undefined)}
          onPointerMove={(event) => {
            const rect = event.currentTarget.getBoundingClientRect();
            inspect(((rect.right - event.clientX) / rect.width) * 60000);
          }}
        >
          <path
            d="M0 0H600 M0 50H600 M0 100H600 M0 0V100 M150 0V100 M300 0V100 M450 0V100 M600 0V100"
            stroke="var(--line)"
            strokeWidth="1"
            vectorEffect="non-scaling-stroke"
          />
          <path
            d={line}
            stroke="var(--text)"
            fill="none"
            vectorEffect="non-scaling-stroke"
          />
          {last && (
            <path
              d={`M${x(last[0])} ${y(last[column])}h0.01`}
              vectorEffect="non-scaling-stroke"
              stroke="var(--text)"
              strokeWidth="4"
              strokeLinecap="round"
            />
          )}
          {sample && (
            <line
              x1={x(sample[0])}
              x2={x(sample[0])}
              y2="100"
              stroke="var(--muted)"
              strokeDasharray="3 3"
              vectorEffect="non-scaling-stroke"
            />
          )}
        </svg>
        <div className="time-axis mono">
          <span>−60 с</span>
          <span>−45 с</span>
          <span>−30 с</span>
          <span>−15 с</span>
          <span>Сейчас</span>
        </div>
      </div>
    </figure>
  );
}

export function Traffic({ state }: Props) {
  return (
    <section className="scroll dashboard" aria-label="Traffic Dashboard">
      {state.history.length ? (
        <>
          <Plot state={state} column={1} />
          <Plot state={state} column={2} />
        </>
      ) : (
        <div className="empty">
          <strong>
            {state.mode === "Off"
              ? "Нет подключения"
              : "Ожидание данных Clash API"}
          </strong>
          {state.mode === "Off" &&
            "Включите Proxy или TUN, чтобы увидеть графики трафика."}
        </div>
      )}
    </section>
  );
}
