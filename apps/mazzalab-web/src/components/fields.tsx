import { useEffect, useRef, useState, type ReactNode } from "react";
import { formatTime, parseTime } from "../format";

/** Shared behaviour: edit locally, commit on Enter or blur, revert on Escape. */
export function useDraft(value: string): [string, (next: string) => void, () => void] {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  return [draft, setDraft, () => setDraft(value)];
}

export function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <label className="field">
      <span className="field-label">{label}</span>
      {children}
    </label>
  );
}

export function TextField({
  label,
  value,
  onCommit,
  multiline = false,
  code = false,
  placeholder,
  list,
}: {
  label: string;
  value: string;
  onCommit: (value: string) => void;
  multiline?: boolean;
  /** A tall, monospaced editor, for source code. */
  code?: boolean;
  placeholder?: string;
  /** The id of a datalist to suggest from. */
  list?: string;
}) {
  const [draft, setDraft, revert] = useDraft(value);
  const commit = () => {
    if (draft !== value) onCommit(draft);
  };
  const common = {
    value: draft,
    placeholder,
    onChange: (event: { target: { value: string } }) => setDraft(event.target.value),
    onBlur: commit,
  };
  return (
    <Field label={label}>
      {multiline ? (
        <textarea
          {...common}
          rows={code ? 14 : 3}
          className={code ? "code" : undefined}
          spellCheck={code ? false : undefined}
          onKeyDown={(event) => {
            if (event.key === "Escape") revert();
          }}
        />
      ) : (
        <input
          {...common}
          list={list}
          onKeyDown={(event) => {
            if (event.key === "Enter") commit();
            if (event.key === "Escape") revert();
          }}
        />
      )}
    </Field>
  );
}

/** A colour, `#rrggbb`, committed when the picker closes rather than at every step. */
export function ColorField({ label, value, onCommit }: { label: string; value: string; onCommit: (value: string) => void }) {
  const input = useRef<HTMLInputElement>(null);
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const commit = useRef(onCommit);
  commit.current = onCommit;
  useEffect(() => {
    const element = input.current;
    if (!element) return;
    const changed = () => element.value !== value && commit.current(element.value);
    element.addEventListener("change", changed);
    return () => element.removeEventListener("change", changed);
  }, [value]);
  return (
    <Field label={label}>
      <input ref={input} type="color" className="color-input" value={draft} onChange={(event) => setDraft(event.target.value)} />
    </Field>
  );
}

export function TimeField({
  label,
  value,
  onCommit,
  optional = false,
}: {
  label: string;
  value: number | undefined;
  onCommit: (value: number | undefined) => void;
  optional?: boolean;
}) {
  const shown = value === undefined ? "" : formatTime(value);
  const [draft, setDraft, revert] = useDraft(shown);
  const [invalid, setInvalid] = useState(false);
  const commit = () => {
    if (draft === shown) return;
    if (draft.trim() === "" && optional) {
      setInvalid(false);
      onCommit(undefined);
      return;
    }
    const parsed = parseTime(draft);
    setInvalid(parsed === null);
    if (parsed !== null) onCommit(parsed);
  };
  return (
    <Field label={label}>
      <input
        className={invalid ? "invalid" : undefined}
        value={draft}
        placeholder={optional ? "—" : "0:00.00"}
        onChange={(event) => setDraft(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") commit();
          if (event.key === "Escape") {
            setInvalid(false);
            revert();
          }
        }}
      />
    </Field>
  );
}

export function NumberField({
  label,
  value,
  onCommit,
  step = 1,
  min,
}: {
  label: string;
  value: number;
  onCommit: (value: number) => void;
  step?: number;
  min?: number;
}) {
  const [draft, setDraft, revert] = useDraft(String(value));
  const commit = () => {
    const parsed = Number.parseFloat(draft.replace(",", "."));
    if (Number.isFinite(parsed) && parsed !== value) onCommit(min === undefined ? parsed : Math.max(min, parsed));
    else revert();
  };
  return (
    <Field label={label}>
      <input
        type="number"
        step={step}
        min={min}
        value={draft}
        onChange={(event) => setDraft(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") commit();
          if (event.key === "Escape") revert();
        }}
      />
    </Field>
  );
}

export function SelectField<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (value: T) => void;
}) {
  return (
    <Field label={label}>
      <select value={value} onChange={(event) => onChange(event.target.value as T)}>
        {options.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </select>
    </Field>
  );
}

export function CheckField({
  label,
  checked,
  onChange,
}: {
  label: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <label className="check">
      <input type="checkbox" checked={checked} onChange={(event) => onChange(event.target.checked)} />
      {label}
    </label>
  );
}

/** A level in dB with a fader next to the number. */
export function LevelField({
  label,
  value,
  onCommit,
  min = -60,
  max = 12,
}: {
  label: string;
  value: number;
  onCommit: (value: number) => void;
  min?: number;
  max?: number;
}) {
  // While the fader is dragged the number follows it; the value is only
  // sent when the fader is released.
  const [dragging, setDragging] = useState<number | null>(null);
  const shown = dragging ?? value;
  const [draft, setDraft, revert] = useDraft((Math.round(shown * 10) / 10).toFixed(1));
  const commitText = () => {
    const parsed = Number.parseFloat(draft.replace(",", "."));
    if (Number.isFinite(parsed) && parsed !== value) onCommit(Math.min(max, parsed));
    else revert();
  };
  return (
    <Field label={label}>
      <div className="level">
        <input
          type="range"
          min={min}
          max={max}
          step={0.5}
          value={Math.max(min, shown)}
          onChange={(event) => setDragging(Number(event.target.value))}
          onPointerUp={() => {
            if (dragging !== null && dragging !== value) onCommit(dragging);
            setDragging(null);
          }}
          onKeyUp={() => {
            if (dragging !== null && dragging !== value) onCommit(dragging);
            setDragging(null);
          }}
          onDoubleClick={() => onCommit(0)}
        />
        <span className="unit-input">
          <input
            inputMode="decimal"
            value={draft}
            onChange={(event) => setDraft(event.target.value)}
            onBlur={commitText}
            onFocus={(event) => event.target.select()}
            onKeyDown={(event) => {
              if (event.key === "Enter") commitText();
              if (event.key === "Escape") revert();
            }}
          />
          <span>dB</span>
        </span>
      </div>
    </Field>
  );
}

/**
 * A key combination, set by pressing it. Escape leaves it as it was and
 * Backspace clears it; `accept` can refuse a key with a reason.
 */
export function HotkeyField({
  label,
  value,
  onCommit,
  nameOf,
  refuse,
  placeholder,
}: {
  label: string;
  value: string | undefined;
  onCommit: (value: string | undefined) => void;
  /** Names a key press, or returns null for one that is not a key yet. */
  nameOf: (event: React.KeyboardEvent<HTMLInputElement>) => string | null;
  /** The reason a key cannot be used, if there is one. */
  refuse: (hotkey: string) => string | null;
  placeholder: string;
}) {
  const [problem, setProblem] = useState<string | null>(null);
  return (
    <Field label={label}>
      <input
        className={problem ? "hotkey invalid" : "hotkey"}
        readOnly
        value={value ?? ""}
        placeholder={placeholder}
        title={problem ?? undefined}
        onBlur={() => setProblem(null)}
        onKeyDown={(event) => {
          if (event.key === "Tab") return;
          event.preventDefault();
          event.stopPropagation();
          if (event.key === "Escape") return event.currentTarget.blur();
          if (event.key === "Backspace" || event.key === "Delete") {
            setProblem(null);
            if (value !== undefined) onCommit(undefined);
            return;
          }
          const hotkey = nameOf(event);
          if (hotkey === null) return;
          const reason = refuse(hotkey);
          setProblem(reason);
          if (reason === null && hotkey !== value) onCommit(hotkey);
        }}
      />
    </Field>
  );
}
