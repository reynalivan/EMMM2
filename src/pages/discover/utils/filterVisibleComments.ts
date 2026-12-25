import type { DiscoverCommentDto } from '@/shared/api/tauri/bindings';

export function isTrashedComment(post: DiscoverCommentDto): boolean {
  const labels = post.labels ?? [];
  if (labels.some((label) => label.trim().toLowerCase() === 'trashed')) {
    return true;
  }
  const plain = post.body_html
    .replace(/<[^>]*>/g, ' ')
    .replace(/\s+/g, ' ')
    .trim()
    .toLowerCase();
  return plain === '[trashed]' || plain === 'trashed';
}

export function filterVisibleComments(comments: DiscoverCommentDto[]): DiscoverCommentDto[] {
  return comments.filter((post) => !isTrashedComment(post));
}
