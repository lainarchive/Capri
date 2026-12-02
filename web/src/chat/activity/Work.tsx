// What a SESSIONS agent showed of its work inside one turn's activity line: a file edit's change (DiffView), its
// todo list (PlanList) and its thinking (ThinkingText). The adapters send all three in one agent-neutral shape
// (`tool.diff`, `plan`, `thinking.text`); an agent that sends none of them shows none of these.
import { Fragment, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import type { DiffFile, PlanItem } from "../../lib/protocol";
import { t, type Key } from "../../i18n";
import { ChevronRight } from "../../ui";
import { diffRows, gutterWidth } from "./diffLines";
import { previewableFile } from "../../threads/preview";
import "./work.css";

/** One file's change: path and counts, then its lines in mono with their old and new line numbers (diffLines.ts),
 *  capped in height with their own scroll. A hunk header is a thin rule between hunks. The numbers are drawn from data
 *  attributes, so a line's text (and what a copy takes) is the line alone. */
function DiffFileView({
  f,
  onPreview,
  onComment,
}: {
  f: DiffFile;
  onPreview?: (path: string) => void;
  onComment?: (path: string, side: "old" | "new", line: number, lineText: string, comment: string) => void;
}) {
  const rows = diffRows(f.lines);
  const w = gutterWidth(rows);
  const [active, setActive] = useState<{ side: "old" | "new"; line: number; lineText: string } | null>(null);
  const [comment, setComment] = useState("");
  const gutter = (side: "old" | "new", line: number | undefined) => {
    const className = `dv-no ${side === "old" ? "o" : "n"}${onComment ? " comment-gutter" : ""}`;
    if (onComment && line !== undefined) {
      return (
        <button
          type="button"
          className={className}
          data-n={line}
          aria-label={`Comment on ${side} line ${line}`}
          data-tooltip={`Comment on ${side} line ${line}`}
          onClick={() => {
            setActive({ side, line, lineText: rows.find((row) => row[side] === line)?.text ?? "" });
            setComment("");
          }}
        />
      );
    }
    return <span className={className} data-n={line ?? ""} aria-hidden />;
  };
  return (
    <div className="dv-file" data-testid="diff-file">
      <div className="dv-head">
        <span className="dv-path" title={f.path}>
          {f.path}
        </span>
        {f.kind === "add" && <span className="dv-kind">{t("diff.new")}</span>}
        {f.kind === "delete" && <span className="dv-kind">{t("diff.deleted")}</span>}
        {f.added > 0 && <span className="dv-add">+{f.added}</span>}
        {f.removed > 0 && <span className="dv-del">−{f.removed}</span>}
        {onPreview && previewableFile(f.path) && <button type="button" className="ui-btn" onClick={() => onPreview(f.path)} data-testid="diff-preview">{t("pn.preview")}</button>}
      </div>
      <div
        className={`dv-body${w ? " num" : ""}`}
        data-testid="diff-body"
        style={w ? ({ "--dv-w": `${w}ch` } as CSSProperties) : undefined}
      >
        {rows.map((r, i) =>
          r.kind === "hunk" ? (
            i > 0 ? <div key={i} className="dv-l hunk" data-kind="hunk" aria-hidden /> : null
          ) : (
            <Fragment key={i}>
              <div className={`dv-l ${r.kind}`} data-kind={r.kind} data-old={r.old} data-new={r.new}>
                {w ? <>{gutter("old", r.old)}{gutter("new", r.new)}</> : null}
                {r.text || " "}
              </div>
              {active && (active.side === "old" ? r.old : r.new) === active.line && (
                <div className="dv-comment" data-testid="diff-comment-editor">
                  <textarea
                    autoFocus
                    aria-label="Review comment"
                    placeholder="Add a review comment"
                    value={comment}
                    onChange={(event) => setComment(event.target.value)}
                  />
                  <div className="dv-comment-actions">
                    <button type="button" className="st-btn primary" disabled={!comment.trim()} onClick={() => {
                      onComment?.(f.path, active.side, active.line, active.lineText, comment.trim());
                      setActive(null);
                      setComment("");
                    }}>Add</button>
                    <button type="button" className="st-btn" onClick={() => { setActive(null); setComment(""); }}>Cancel</button>
                  </div>
                </div>
              )}
            </Fragment>
          ),
        )}
        {f.more ? <div className="dv-l more">{t("diff.more", { n: f.more })}</div> : null}
      </div>
    </div>
  );
}

/** A file edit's change, per file. Opened by a click, it scrolls itself into view (only then: never while an
 *  answer streams). */
export function DiffView({
  files,
  onPreview,
  onComment,
}: {
  files: DiffFile[];
  onPreview?: (path: string) => void;
  onComment?: (path: string, side: "old" | "new", line: number, lineText: string, comment: string) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  // a block body: newer Chromium (WebView2) returns a Promise from scrollIntoView, which React would then call as
  // this effect's cleanup when the diff closes or its turn is taken back ("destroy is not a function", blank app)
  useLayoutEffect(() => {
    ref.current?.scrollIntoView?.({ block: "nearest" });
  }, []);
  return (
    <div className="dv" data-testid="diff-view" ref={ref}>
      {files.map((f, i) => (
        <DiffFileView key={`${f.path}-${i}`} f={f} onPreview={onPreview} onComment={onComment} />
      ))}
    </div>
  );
}

const PLAN_STATE: Record<PlanItem["status"], Key> = { pending: "plan.pending", in_progress: "plan.doing", completed: "plan.done" };

/** The agent's todo list, one row per item; the list changes in place as the agent updates it. */
export function PlanList({ items }: { items: PlanItem[] }) {
  const done = items.filter((i) => i.status === "completed").length;
  return (
    <div className="pl" data-testid="plan">
      <div className="pl-head">{t("plan.count", { done, n: items.length })}</div>
      {items.map((i, k) => (
        <div key={k} className={`pl-row ${i.status}`} data-testid="plan-row" data-status={i.status}>
          <span className="pl-box" aria-label={t(PLAN_STATE[i.status])} role="img">
            {i.status === "completed" ? "✓" : i.status === "in_progress" ? "•" : ""}
          </span>
          <span className="pl-t">{i.text}</span>
        </div>
      ))}
    </div>
  );
}

/** `name` spans as inline code, the way the answer shows them; the rest of markdown stays plain text here. */
function inlineCode(text: string): ReactNode[] {
  return text.split(/`([^`\n]+)`/).map((part, i) => (i % 2 ? <code key={i}>{part}</code> : part));
}

/** What the agent thought: one quiet line, closed by default; a click opens the text. */
export function ThinkingText({ text }: { text: string }) {
  const [open, setOpen] = useState(false);
  return (
    <div className={`th${open ? " open" : ""}`} data-testid="thinking">
      <button type="button" className="th-h" aria-expanded={open} onClick={() => setOpen((o) => !o)} data-testid="thinking-toggle">
        {t("think.label")}
        <span className="th-chev" aria-hidden>
          <ChevronRight size={9} />
        </span>
      </button>
      {open && (
        <div className="th-body" data-testid="thinking-text">
          {inlineCode(text.trim())}
        </div>
      )}
    </div>
  );
}
