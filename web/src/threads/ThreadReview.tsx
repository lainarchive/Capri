import { useEffect, useState } from "react";
import { useStore } from "../state/store";
import { GitWorkspace } from "../elsewhere/PanelTabs";
import { t } from "../i18n";
import type { GitStatus } from "../threads/types";

export async function loadThreadReview(
  status: () => Promise<GitStatus>,
  diff: (path: string) => Promise<{ diff: string }>,
) {
  const git = await status();
  const path = git.files[0]?.path ?? null;
  return { status: git, path, diff: path ? (await diff(path)).diff : "" };
}

export function ThreadReview({ bot, thread }: { bot: string; thread: string }) {
  const s = useStore();
  const chat = s.chats[`fold:${bot}:${thread}`];
  const [status, setStatus] = useState<GitStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [diff, setDiff] = useState("");
  const [compareUrl, setCompareUrl] = useState<string | null>(null);
  const signature = chat?.turn?.steps.flatMap((step) => step.diff?.map((file) => file.path) ?? []).join("|") ?? "";
  const fallback = chat?.lastTurn?.steps.flatMap((step) => step.diff ?? []) ?? [];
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
    void s.threadGitDiff(bot, thread, selected).then((result) => setDiff(result.diff)).catch((reason) => setDiff(String(reason)));
  }, [bot, thread, selected, signature, s.threadGitDiff]);
  if (!status) return error && fallback.length
    ? <section className="thread-review" data-testid="thread-review-fallback">{fallback.map((file) => <details key={file.path}><summary>{file.path}</summary><pre className="pn-diff">{file.lines.join("\n")}</pre></details>)}</section>
    : error ? <div role="alert" className="thread-review-error">{error}</div> : <div className="thread-review" />;
  return <div className="thread-review">
    <GitWorkspace status={status} compareUrl={compareUrl}
      selectedPath={selected} fileDiff={diff} onSelectFile={setSelected}
      onRevert={async (path) => {
        if (!window.confirm(t("pn.confirmRevert", { file: path }))) return;
        await s.threadGitRevert(bot, thread, path);
        await reload();
      }}
      onCommit={async () => {
        const message = window.prompt(t("pn.commitMessage"));
        if (message?.trim()) await s.threadGitCommit(bot, thread, message);
        await reload();
      }}
      onPush={async () => {
        const result = await s.threadGitPush(bot, thread);
        setCompareUrl(result.compare_url);
      }}
    />
    {error && <p role="status">{error}</p>}
  </div>;
}
