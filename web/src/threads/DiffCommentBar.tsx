import { useStore } from "../state/store";
import { threadKey } from "./types";

export function DiffCommentBar({ bot, thread }: { bot: string; thread: string }) {
  const s = useStore();
  const count = s.diffComments[threadKey(bot, thread)]?.length ?? 0;
  if (!count) return null;
  return (
    <div className="diff-comment-bar" data-testid="diff-comment-bar">
      <span>{count} review {count === 1 ? "comment" : "comments"}</span>
      <button type="button" className="st-btn primary" onClick={() => void s.sendDiffComments(bot, thread)}>
        Send {count} comments
      </button>
    </div>
  );
}
