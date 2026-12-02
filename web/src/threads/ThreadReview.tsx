import { useEffect, useState } from "react";
import { useStore } from "../state/store";
import { GitWorkspace } from "../elsewhere/PanelTabs";
import { t } from "../i18n";
import type { GitStatus } from "../threads/types";
import type { DiffFile } from "../lib/protocol";
import { DiffView } from "../chat/activity/Work";
import { DiffCommentBar } from "./DiffCommentBar";
import { savePreviewUrl } from "./preview";

export function parseReviewDiff(path: string, patch: string, status = " M", added = 0, removed = 0): DiffFile {
  const lines = patch.split(/\r?\n/).filter((line) =>
    line.startsWith("@@") || line.startsWith("\\") || line.startsWith("+") && !line.startsWith("+++") ||
    line.startsWith("-") && !line.startsWith("---") || line.startsWith(" "),
  );
  const code = status.includes("?") || status.includes("A") ? "add" : status.includes("D") ? "delete" : "update";
  return { path, kind: code, lines, added, removed };
}

export async function loadThreadReview(
  status: () => Promise<GitStatus>,
  diff: (path: string) => Promise<{ diff: string }>,
) {
  const git = await status();
  const file = git.files[0];
  return { status: git, path: file?.path ?? null, diff: file ? parseReviewDiff(file.path, (await diff(file.path)).diff, file.status, file.added, file.removed) : null };
}

export function ThreadReview({ bot, thread }: { bot: string; thread: string }) {
  const s = useStore();
  const chat = s.chats[`fold:${bot}:${thread}`];
  const [status, setStatus] = useState<GitStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [diff, setDiff] = useState<DiffFile | null>(null);
  const [compareUrl, setCompareUrl] = useState<string | null>(null);
  const signature = chat?.turn?.steps.flatMap((step) => step.diff?.map((file) => file.path) ?? []).join("|") ?? "";
  const fallback = chat?.lastTurn?.steps.flatMap((step) => step.diff ?? []) ?? [];
  const onComment = (path: string, side: "old" | "new", line: number, lineText: string, comment: string) =>
    s.addDiffComment(bot, thread, { id: `${Date.now()}-${Math.random()}`, path, side, line, lineText, comment });
  const reload = async () => {
    try {
      const result = await s.threadGitStatus(bot, thread);
      setStatus(result);
      setSelected((current) => current && result.files.some((file) => file.path === current) ? current : result.files[0]?.path ?? null);
      setError(null);
    }
    catch (reason) { setStatus(null); setError(reason instanceof Error ? reason.message : String(reason)); }
  };
  useEffect(() => { void reload(); }, [bot, thread, signature, chat?.lastTurn?.id]);
  useEffect(() => {
    if (!selected) return;
    let active = true;
    const file = status?.files.find((row) => row.path === selected);
    void s.threadGitDiff(bot, thread, selected).then((result) => active && setDiff(parseReviewDiff(selected, result.diff, file?.status, file?.added, file?.removed))).catch(() => active && setDiff(null));
    return () => { active = false; };
  }, [bot, thread, selected, signature, status, s.threadGitDiff]);
  if (!status) return error && fallback.length
    ? <section className="thread-review" data-testid="thread-review-fallback"><DiffView files={fallback} onPreview={(path) => { savePreviewUrl(bot, thread, path); s.setPanelTab("preview"); }} onComment={onComment} /><DiffCommentBar bot={bot} thread={thread} /></section>
    : error ? <div role="alert" className="thread-review-error">{error}</div> : <div className="thread-review" />;
  return <div className="thread-review">
    <GitWorkspace status={status} compareUrl={compareUrl} reviewLayout
      selectedPath={selected} fileDiff={diff} onSelectFile={setSelected}
      onPreviewFile={(path) => { savePreviewUrl(bot, thread, path); s.setPanelTab("preview"); }}
      onComment={onComment}
      onRevert={async (path) => {
        if (!window.confirm(t("pn.confirmRevert", { file: path }))) return;
        await s.threadGitRevert(bot, thread, path);
        await reload();
      }}
      onCommit={async (message) => {
        await s.threadGitCommit(bot, thread, message);
        await reload();
      }}
      onPush={async () => {
        const result = await s.threadGitPush(bot, thread);
        setCompareUrl(result.compare_url);
      }}
    />
    {error && <p role="status">{error}</p>}
    <DiffCommentBar bot={bot} thread={thread} />
  </div>;
}
