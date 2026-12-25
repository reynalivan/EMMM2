import { useState } from 'react';
import { MessageSquare, Pin, User } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands, type DiscoverCommentDto } from '@/shared/api/tauri/bindings';
import { DiscoverRichText } from '../DiscoverRichText';
import { filterVisibleComments, isTrashedComment } from '../../utils/filterVisibleComments';

function CommunityPostCard({ post }: { post: DiscoverCommentDto }) {
  const { t } = useTranslation('discover');
  const [repliesOpen, setRepliesOpen] = useState(false);
  const [replies, setReplies] = useState<DiscoverCommentDto[]>([]);
  const [loadingReplies, setLoadingReplies] = useState(false);
  const replyCount = post.reply_count ?? 0;

  const handleToggleReplies = async () => {
    const nextOpen = !repliesOpen;
    setRepliesOpen(nextOpen);
    if (nextOpen && replies.length === 0 && typeof commands.discoverGetPostReplies === 'function') {
      setLoadingReplies(true);
      try {
        const fetched = await commands.discoverGetPostReplies(post.id, 1);
        setReplies((fetched ?? []).filter((reply) => !isTrashedComment(reply)));
      } catch {
        setReplies([]);
      } finally {
        setLoadingReplies(false);
      }
    }
  };

  return (
    <div className="space-y-1.5 rounded-lg border border-base-content/10 bg-base-100 p-3">
      <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
        <div className="flex flex-wrap items-center gap-1.5">
          {post.author_avatar ? (
            <img
              src={post.author_avatar}
              alt=""
              loading="lazy"
              className="h-4 w-4 rounded-full object-cover"
            />
          ) : (
            <User className="h-3 w-3 text-base-content/55" aria-hidden="true" />
          )}
          <span className="font-semibold text-base-content">{post.author_name}</span>
          {post.is_pinned && (
            <span className="badge badge-xs badge-primary gap-0.5">
              <Pin className="h-2.5 w-2.5" aria-hidden="true" />
              {t('detail.pinned_badge')}
            </span>
          )}
          {(post.labels ?? []).map((label: string) => (
            <span key={label} className="badge badge-xs badge-ghost">
              {label}
            </span>
          ))}
        </div>
        {post.stamp_score !== 0 && (
          <span className="font-mono text-base-content/60 tabular-nums">+{post.stamp_score}</span>
        )}
      </div>
      <DiscoverRichText html={post.body_html} emptyText="" />
      {replyCount > 0 && (
        <div className="pt-1">
          <button
            type="button"
            className="btn btn-ghost btn-xs text-[11px] text-primary"
            onClick={() => void handleToggleReplies()}
          >
            {repliesOpen
              ? t('detail.hide_replies', 'Hide replies')
              : t('detail.view_replies', {
                  count: replyCount,
                  defaultValue: `View replies (${replyCount})`,
                })}
          </button>
          {repliesOpen && (
            <div className="mt-2 space-y-1.5 border-l-2 border-base-content/15 pl-3">
              {loadingReplies ? (
                <span className="text-[11px] text-base-content/60">
                  {t('detail.loading_replies', 'Loading replies...')}
                </span>
              ) : replies.length === 0 ? (
                <span className="text-[11px] text-base-content/50">
                  {t('detail.no_replies', 'No replies found.')}
                </span>
              ) : (
                replies.map((reply) => (
                  <div key={reply.id} className="space-y-1 rounded bg-base-200/60 p-2 text-[11px]">
                    <div className="font-semibold text-base-content">{reply.author_name}</div>
                    <DiscoverRichText html={reply.body_html} emptyText="" />
                  </div>
                ))
              )}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

export function CommunityPostsSection({
  comments,
  embedded = false,
}: {
  comments: DiscoverCommentDto[];
  embedded?: boolean;
}) {
  const { t } = useTranslation('discover');
  const visibleComments = filterVisibleComments(comments);
  if (visibleComments.length === 0) return null;

  if (embedded) {
    return (
      <div className="space-y-2.5">
        {visibleComments.map((post) => (
          <CommunityPostCard key={post.id} post={post} />
        ))}
      </div>
    );
  }

  return (
    <details
      open={visibleComments.length <= 5}
      className="rounded-xl border border-base-content/10 bg-base-200 px-4 py-3"
    >
      <summary className="flex cursor-pointer items-center gap-2 text-xs font-semibold text-base-content/75">
        <MessageSquare className="h-3.5 w-3.5 text-primary" aria-hidden="true" />
        <span>{t('detail.community_posts', { count: visibleComments.length })}</span>
      </summary>
      <div className="mt-3 space-y-2.5 border-t border-base-content/10 pt-3">
        {visibleComments.map((post) => (
          <CommunityPostCard key={post.id} post={post} />
        ))}
      </div>
    </details>
  );
}
