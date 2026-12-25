import { useMemo, useState, type ReactNode } from 'react';
import { ExternalLink, ImageOff } from 'lucide-react';
import { isSafeExternalHttpUrl, openSafeExternalUrl } from '@/shared/lib/externalUrl';

interface DiscoverRichTextProps {
  html?: string | null;
  fallbackLines?: string[];
  emptyText: string;
}

function RichImage({ src, alt }: { src: string; alt: string }) {
  const [failed, setFailed] = useState(false);
  if (failed) {
    return (
      <span className="my-2 inline-flex items-center gap-1.5 rounded-lg border border-base-content/10 bg-base-300/60 px-2.5 py-1.5 text-[11px] text-base-content/60">
        <ImageOff className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
        <span>{alt || src}</span>
      </span>
    );
  }
  return (
    <img
      src={src}
      alt={alt}
      loading="lazy"
      decoding="async"
      onError={() => setFailed(true)}
      className="my-2 max-h-72 max-w-full rounded-lg border border-base-content/10 object-contain"
    />
  );
}

function isSafeHttpsImage(raw: string): boolean {
  try {
    const parsed = new URL(raw.trim());
    return (
      parsed.protocol === 'https:' &&
      Boolean(parsed.hostname) &&
      parsed.username === '' &&
      parsed.password === ''
    );
  } catch {
    return false;
  }
}

function renderNode(node: Node, key: string): ReactNode {
  if (node.nodeType === Node.TEXT_NODE) {
    return node.textContent;
  }
  if (node.nodeType !== Node.ELEMENT_NODE) {
    return null;
  }

  const el = node as Element;
  const tag = el.tagName.toLowerCase();
  const children = Array.from(el.childNodes).map((child, idx) =>
    renderNode(child, `${key}-${idx}`),
  );

  switch (tag) {
    case 'br':
      return <br key={key} />;
    case 'hr':
      return <hr key={key} className="my-3 border-base-content/10" />;
    case 'h1':
    case 'h2':
      return (
        <h4 key={key} className="mt-3 first:mt-0 text-sm font-semibold text-base-content">
          {children}
        </h4>
      );
    case 'h3':
    case 'h4':
      return (
        <h5 key={key} className="mt-2.5 first:mt-0 text-xs font-semibold text-base-content">
          {children}
        </h5>
      );
    case 'p':
      return (
        <p key={key} className="break-words text-xs leading-relaxed text-base-content/85">
          {children}
        </p>
      );
    case 'b':
    case 'strong':
      return (
        <strong key={key} className="font-semibold text-base-content">
          {children}
        </strong>
      );
    case 'i':
    case 'em':
      return (
        <em key={key} className="italic">
          {children}
        </em>
      );
    case 'u':
      return (
        <span key={key} className="underline underline-offset-2">
          {children}
        </span>
      );
    case 's':
    case 'del':
      return (
        <del key={key} className="line-through opacity-75">
          {children}
        </del>
      );
    case 'code':
      return (
        <code
          key={key}
          className="rounded border border-base-content/10 bg-base-300/70 px-1.5 py-0.5 font-mono text-[11px] text-base-content"
        >
          {children}
        </code>
      );
    case 'pre':
      return (
        <pre
          key={key}
          className="my-2 overflow-x-auto rounded-lg border border-base-content/10 bg-base-300/70 p-2.5 font-mono text-[11px] leading-relaxed text-base-content"
        >
          {children}
        </pre>
      );
    case 'ul':
      return (
        <ul key={key} className="my-1.5 list-disc space-y-1 pl-5 text-xs text-base-content/85">
          {children}
        </ul>
      );
    case 'ol':
      return (
        <ol key={key} className="my-1.5 list-decimal space-y-1 pl-5 text-xs text-base-content/85">
          {children}
        </ol>
      );
    case 'li':
      return (
        <li key={key} className="break-words leading-relaxed">
          {children}
        </li>
      );
    case 'blockquote':
      return (
        <blockquote
          key={key}
          className="my-2 border-l-2 border-primary/50 pl-3 text-xs italic text-base-content/75"
        >
          {children}
        </blockquote>
      );
    case 'a': {
      const href = el.getAttribute('href') ?? '';
      if (!isSafeExternalHttpUrl(href)) {
        return <span key={key}>{children}</span>;
      }
      return (
        <button
          key={key}
          type="button"
          onClick={() => void openSafeExternalUrl(href)}
          title={href}
          className="inline-flex cursor-pointer items-center gap-0.5 font-medium text-primary underline underline-offset-2 hover:text-primary/80"
        >
          <span>{children}</span>
          <ExternalLink className="inline h-3 w-3 shrink-0" aria-hidden="true" />
        </button>
      );
    }
    case 'img': {
      const src = el.getAttribute('src') ?? '';
      if (!isSafeHttpsImage(src)) return null;
      return <RichImage key={key} src={src} alt={el.getAttribute('alt') ?? ''} />;
    }
    default:
      return <span key={key}>{children}</span>;
  }
}

export function DiscoverRichText({ html, fallbackLines = [], emptyText }: DiscoverRichTextProps) {
  const trimmedHtml = html?.trim() ?? '';
  const parsedNodes = useMemo(() => {
    if (!trimmedHtml || typeof DOMParser === 'undefined') return null;
    const doc = new DOMParser().parseFromString(trimmedHtml, 'text/html');
    const nodes = Array.from(doc.body.childNodes)
      .map((node, idx) => renderNode(node, `rich-${idx}`))
      .filter((node) => node !== null);
    return nodes.length > 0 ? nodes : null;
  }, [trimmedHtml]);

  if (parsedNodes) {
    return <div className="space-y-2">{parsedNodes}</div>;
  }

  if (fallbackLines.length > 0) {
    return (
      <div className="space-y-2">
        {fallbackLines.map((line, idx) => (
          <p key={idx} className="break-words text-xs leading-relaxed text-base-content/85">
            {line}
          </p>
        ))}
      </div>
    );
  }

  return <p className="text-xs italic text-base-content/65">{emptyText}</p>;
}
