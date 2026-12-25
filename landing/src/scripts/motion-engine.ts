import Lenis from 'lenis';
import { animate, inView, scroll, stagger } from 'motion';

const reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
const finePointer = window.matchMedia('(hover: hover) and (pointer: fine)').matches;

// 1. Silky desktop smooth wheel scrolling via Lenis (disabled on touch & reduced motion)
let lenis: Lenis | null = null;
if (!reduceMotion && finePointer) {
  lenis = new Lenis({
    lerp: 0.065,
    smoothWheel: true,
    wheelMultiplier: 0.78,
  });

  const raf = (time: number) => {
    lenis?.raf(time);
    requestAnimationFrame(raf);
  };
  requestAnimationFrame(raf);
}

// Smooth anchor navigation integrated with Lenis
document.querySelectorAll<HTMLAnchorElement>('a[href^="#"]').forEach((anchor) => {
  anchor.addEventListener('click', (event) => {
    const href = anchor.getAttribute('href');
    if (!href || href === '#') return;
    const target = document.querySelector<HTMLElement>(href);
    if (!target) return;
    event.preventDefault();
    if (lenis) {
      lenis.scrollTo(target, { offset: -64, duration: 1.1 });
    } else {
      target.scrollIntoView({ behavior: reduceMotion ? 'auto' : 'smooth' });
    }
  });
});

// 2. Mobile nav drawer
const navToggle = document.querySelector<HTMLButtonElement>('.site-nav__toggle');
const mobileDrawer = document.getElementById('mobile-drawer');
if (navToggle && mobileDrawer) {
  navToggle.addEventListener('click', () => {
    const open = mobileDrawer.getAttribute('data-open') === 'true';
    mobileDrawer.setAttribute('data-open', String(!open));
    navToggle.setAttribute('aria-expanded', String(!open));
  });
  mobileDrawer.querySelectorAll('a').forEach((link) => {
    link.addEventListener('click', () => {
      mobileDrawer.setAttribute('data-open', 'false');
      navToggle.setAttribute('aria-expanded', 'false');
    });
  });
}

// 2b. Floating Topbar 3D Reveal — appears smoothly ONLY after scrolling past Hero section
const siteNav = document.querySelector<HTMLElement>('.site-nav');
const heroElForNav = document.querySelector<HTMLElement>('.hero');
if (siteNav && heroElForNav) {
  const updateNavVisibility = () => {
    const heroRect = heroElForNav.getBoundingClientRect();
    const pastHero = heroRect.bottom <= 160;
    siteNav.classList.toggle('is-visible', pastHero);
  };
  updateNavVisibility();
  window.addEventListener('scroll', updateNavVisibility, { passive: true });
}

// 2c. Storage Optimizer kinetic heading: "Reclaim" -> bright blue, "gigabytes" -> italic skew on scroll
const careHeading = document.querySelector<HTMLElement>('[data-care-heading]');
if (careHeading) {
  inView(
    careHeading,
    () => {
      careHeading.classList.add('is-active');
    },
    { margin: '0px 0px -18% 0px' },
  );
}

// 3. Hero 3D Camera Perspective Unfold (scroll-scrubbed rotateX + gentle head recede)
const heroSection = document.querySelector<HTMLElement>('.hero');
const heroStage = document.querySelector<HTMLElement>('.hero-stage');
const heroHead = document.querySelector<HTMLElement>('.hero__head');
if (!reduceMotion && heroSection && heroStage && heroHead) {
  scroll(
    animate(heroStage, {
      transform: [
        'perspective(1400px) rotateX(5.5deg) translateY(6px) scale(0.968)',
        'perspective(1400px) rotateX(0deg) translateY(-10px) scale(1)',
      ],
    }),
    { target: heroSection, offset: ['start start', '42% start'] },
  );
  scroll(
    animate(heroHead, {
      opacity: [1, 0.35],
      transform: ['translateY(0px)', 'translateY(-18px)'],
    }),
    { target: heroSection, offset: ['start start', 'center start'] },
  );
}

// 3c. Animated Hero EMMM Toggle-Switch Logo (1-shot intro toggle + interactive click)
const logoToggle = document.querySelector<HTMLElement>('[data-logo-toggle]');
if (logoToggle) {
  if (!reduceMotion) {
    setTimeout(() => {
      logoToggle.classList.add('is-toggled');
      setTimeout(() => logoToggle.classList.remove('is-toggled'), 950);
    }, 450);
  }
  logoToggle.addEventListener('click', () => {
    logoToggle.classList.toggle('is-toggled');
  });
}

// 3c2. Manifesto Apple-style Scroll-Driven Phrase Illumination + Zoom-In + Action Pops + "Just play." Brush Underline
const manifestoEl = document.querySelector<HTMLElement>('[data-manifesto-reveal]');
if (manifestoEl && !reduceMotion) {
  const segs = Array.from(manifestoEl.querySelectorAll<HTMLElement>('.manifesto__seg'));
  const hlMark = manifestoEl.querySelector<HTMLElement>('.manifesto__hl');
  const actions = Array.from(manifestoEl.querySelectorAll<HTMLElement>('.manifesto__action'));
  const justPlayPath = manifestoEl.querySelector<SVGPathElement>('[data-justplay-path]');
  const jpLen = justPlayPath ? justPlayPath.getTotalLength() : 0;
  if (justPlayPath && jpLen > 0) {
    justPlayPath.style.strokeDasharray = `${jpLen}`;
    justPlayPath.style.strokeDashoffset = `${jpLen}`;
  }
  if (segs.length > 0) {
    scroll(
      (progress: number) => {
        const p = Math.max(0, Math.min(1, progress));
        const total = segs.length;
        segs.forEach((seg, i) => {
          const start = (i / total) * 0.64;
          const end = start + 0.32;
          const t = Math.max(0, Math.min(1, (p - start) / (end - start)));
          seg.style.opacity = (0.24 + t * 0.76).toFixed(3);
        });
        // Smooth fluid zoom-in across the whole manifesto statement
        const zoomScale = 0.935 + Math.sin(Math.min(1, p * 1.15) * (Math.PI / 2)) * 0.085;
        const zoomY = (1 - Math.min(1, p * 1.25)) * 18;
        manifestoEl.style.transform = `translateY(${zoomY.toFixed(1)}px) scale(${zoomScale.toFixed(4)})`;

        if (hlMark) {
          hlMark.classList.toggle('is-flashed', p >= 0.16);
        }
        // Sequential kinetic highlight on Download. -> Recolor. -> Switch.
        actions.forEach((act, idx) => {
          const threshold = 0.32 + idx * 0.13;
          act.classList.toggle('is-lit', p >= threshold);
        });
        // Scroll-drawn brush underline beneath "Just play."
        if (justPlayPath && jpLen > 0) {
          const uProgress = Math.max(0, Math.min(1, (p - 0.56) / 0.36));
          justPlayPath.style.strokeDashoffset = `${(jpLen * (1 - uProgress)).toFixed(1)}`;
        }
      },
      { target: manifestoEl, offset: ['start 90%', 'end 40%'] },
    );
  }
}

// 3c3. Pure Crossfade Autoplay Carousel for #setup (no bottom chip labels)
const setupCarousel = document.querySelector<HTMLElement>('[data-setup-carousel]');
if (setupCarousel) {
  const slides = Array.from(setupCarousel.querySelectorAll<HTMLElement>('[data-setup-slide]'));
  let setupIdx = 0;
  if (!reduceMotion && slides.length > 1) {
    setInterval(() => {
      setupIdx = (setupIdx + 1) % slides.length;
      slides.forEach((s, i) => s.classList.toggle('is-active', i === setupIdx));
    }, 3800);
  }
}

// 3d. Sticky Scroll-Driven Continuous 3D Card-Deck Stage (#discover: 3 chapters, 6 fluid views)
const discoverTrack = document.querySelector<HTMLElement>('.discover-track');
const discoverStage = document.querySelector<HTMLElement>('[data-discover-stage]');
if (discoverStage) {
  const chapters = Array.from(discoverStage.querySelectorAll<HTMLElement>('.discover-ch'));
  const pills = Array.from(discoverStage.querySelectorAll<HTMLButtonElement>('[data-disc-slide]'));
  const slides = Array.from(discoverStage.querySelectorAll<HTMLElement>('[data-disc-panel]'));
  let activeSlide = 0;

  const syncDiscoverMeta = (idx: number) => {
    const clamped = Math.max(0, Math.min(slides.length - 1, idx));
    activeSlide = clamped;
    const chIdx = Math.floor(clamped / 2);
    chapters.forEach((ch, i) => {
      ch.setAttribute('data-state', i === chIdx ? 'active' : 'idle');
    });
    pills.forEach((pill) => {
      const sIdx = Number(pill.dataset.discSlide);
      pill.setAttribute('aria-selected', String(sIdx === clamped));
    });
  };

  const setDiscoverSlideDiscrete = (nextIdx: number) => {
    const clamped = Math.max(0, Math.min(slides.length - 1, nextIdx));
    syncDiscoverMeta(clamped);
    slides.forEach((slide, i) => {
      slide.style.transition = '';
      slide.style.transform = '';
      slide.style.opacity = '';
      slide.style.filter = '';
      slide.style.zIndex = '';
      slide.style.pointerEvents = '';
      slide.classList.toggle('is-active', i === clamped);
      slide.setAttribute('data-pos', i < clamped ? 'prev' : i === clamped ? 'active' : 'next');
    });
  };

  // Continuous fluid scroll interpolation with gentle dwell at each screenshot so it glides like silk
  const renderDiscoverContinuous = (rawFloat: number) => {
    const maxIdx = slides.length - 1;
    const clamped = Math.max(0, Math.min(maxIdx, rawFloat));
    const base = Math.floor(clamped);
    const frac = clamped - base;
    // Gentle dwell plateau around each integer stop, then smooth cubic ease-in-out between views
    const dwell = 0.22;
    let easedFrac = 0;
    if (frac > dwell && frac < 1 - dwell) {
      const t = (frac - dwell) / (1 - 2 * dwell);
      easedFrac = t * t * (3 - 2 * t);
    } else if (frac >= 1 - dwell) {
      easedFrac = 1;
    }
    const scrollFloat = Math.min(maxIdx, base + easedFrac);

    slides.forEach((slide, i) => {
      const d = i - scrollFloat; // 0 = centered, -1 = departed above, +1 = incoming below
      const absD = Math.abs(d);
      slide.style.transition = 'none';

      if (absD > 1.35) {
        slide.style.opacity = '0';
        slide.style.pointerEvents = 'none';
        slide.style.zIndex = '1';
        return;
      }

      // Asymmetric resting offset: odd slides (1, 3, 5) rest slightly lower (+16px) vs even (-6px)
      const restY = i % 2 === 1 ? 16 : -6;
      const yPx = restY + d * 68;
      const zPx = -absD * 95;
      const rotX = d * -7.5;
      const rotY = d * -4.2;
      const scale = 1 - absD * 0.068;
      const opacity = Math.max(0, 1 - Math.pow(absD, 1.45) * 1.05);
      const blurPx = absD < 0.08 ? 0 : Math.min(8, (absD - 0.08) * 6.5);

      slide.style.transform = `perspective(1500px) translate3d(0, ${yPx.toFixed(1)}px, ${zPx.toFixed(1)}px) rotateX(${rotX.toFixed(2)}deg) rotateY(${rotY.toFixed(2)}deg) scale(${scale.toFixed(4)})`;
      slide.style.opacity = opacity.toFixed(3);
      slide.style.filter = blurPx === 0 ? 'none' : `blur(${blurPx.toFixed(2)}px)`;
      slide.style.zIndex = String(Math.round(20 - absD * 10));
      slide.style.pointerEvents = absD < 0.45 ? 'auto' : 'none';
    });

    const nearest = Math.round(scrollFloat);
    if (nearest !== activeSlide) {
      syncDiscoverMeta(nearest);
      slides.forEach((slide, i) => {
        slide.classList.toggle('is-active', i === nearest);
        slide.setAttribute('data-pos', i < nearest ? 'prev' : i === nearest ? 'active' : 'next');
      });
    }
  };

  const scrollToDiscoverSlide = (idx: number) => {
    if (!discoverTrack || !window.matchMedia('(min-width: 1024px)').matches || reduceMotion) return;
    const rect = discoverTrack.getBoundingClientRect();
    const trackTop = rect.top + window.scrollY;
    const scrollable = Math.max(1, discoverTrack.offsetHeight - window.innerHeight);
    const ratio = slides.length > 1 ? idx / (slides.length - 1) : 0;
    const targetY = trackTop + Math.max(0, Math.min(1, ratio)) * scrollable;
    if (lenis) lenis.scrollTo(targetY, { duration: 1.05 });
    else window.scrollTo({ top: targetY, behavior: 'smooth' });
  };

  pills.forEach((pill) => {
    pill.addEventListener('click', () => {
      const idx = Number(pill.dataset.discSlide);
      if (window.matchMedia('(min-width: 1024px)').matches && !reduceMotion) {
        scrollToDiscoverSlide(idx);
      } else {
        setDiscoverSlideDiscrete(idx);
      }
    });
  });

  discoverStage.querySelectorAll<HTMLButtonElement>('[data-jump-slide]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const idx = Number(btn.dataset.jumpSlide);
      if (window.matchMedia('(min-width: 1024px)').matches && !reduceMotion) {
        scrollToDiscoverSlide(idx);
      } else {
        setDiscoverSlideDiscrete(idx);
      }
    });
  });

  if (!reduceMotion && discoverTrack && window.matchMedia('(min-width: 1024px)').matches) {
    renderDiscoverContinuous(0);
    scroll(
      (progress: number) => {
        if (!window.matchMedia('(min-width: 1024px)').matches) return;
        const p = Math.max(0, Math.min(1, progress));
        renderDiscoverContinuous(p * (slides.length - 1));
      },
      { target: discoverTrack, offset: ['start start', 'end end'] },
    );
  } else {
    setDiscoverSlideDiscrete(0);
  }
}

// 3e. Continuous Scroll-Scrubbed Switcher for #manager (GIMI -> EFMI) & #keyviewer (HUD -> Overlay) + Scrubbed Pill
const initContinuousShowcase = (
  trackSel: string,
  stageSel: string,
  scope: 'manager' | 'keyviewer',
  axis: 'x' | 'y',
) => {
  const track = document.querySelector<HTMLElement>(trackSel);
  const stage = document.querySelector<HTMLElement>(stageSel);
  if (!track || !stage || reduceMotion || !window.matchMedia('(min-width: 1024px)').matches) return;

  const root = track.querySelector<HTMLElement>(`[data-showcase="${scope}"]`);
  if (!root) return;
  const tabs = Array.from(root.querySelectorAll<HTMLButtonElement>('[role="tab"]'));
  const panels = Array.from(stage.querySelectorAll<HTMLElement>('[role="tabpanel"]'));
  if (tabs.length < 2 || panels.length < 2) return;

  stage.classList.add('is-continuous');
  panels.forEach((p) => p.removeAttribute('hidden'));

  let activeIdx = 0;

  const scrollToIdx = (idx: number) => {
    const rect = track.getBoundingClientRect();
    const trackTop = rect.top + window.scrollY;
    const scrollable = Math.max(1, track.offsetHeight - window.innerHeight);
    const ratio = tabs.length > 1 ? idx / (tabs.length - 1) : 0;
    const targetY = trackTop + Math.max(0, Math.min(1, ratio)) * scrollable;
    if (lenis) lenis.scrollTo(targetY, { duration: 0.95 });
    else window.scrollTo({ top: targetY, behavior: 'smooth' });
  };

  tabs.forEach((tab, idx) => {
    tab.addEventListener(
      'click',
      (e) => {
        if (!window.matchMedia('(min-width: 1024px)').matches) return;
        e.stopImmediatePropagation();
        scrollToIdx(idx);
      },
      true,
    );
  });

  const renderFloat = (rawFloat: number) => {
    const maxIdx = panels.length - 1;
    const clamped = Math.max(0, Math.min(maxIdx, rawFloat));
    const base = Math.floor(clamped);
    const frac = clamped - base;
    const dwell = 0.2;
    let easedFrac = 0;
    if (frac > dwell && frac < 1 - dwell) {
      const t = (frac - dwell) / (1 - 2 * dwell);
      easedFrac = t * t * (3 - 2 * t);
    } else if (frac >= 1 - dwell) {
      easedFrac = 1;
    }
    const scrollFloat = Math.min(maxIdx, base + easedFrac);

    panels.forEach((panel, i) => {
      const d = i - scrollFloat;
      const absD = Math.abs(d);
      panel.style.transition = 'none';
      if (absD > 1.25) {
        panel.style.opacity = '0';
        panel.style.pointerEvents = 'none';
        panel.style.zIndex = '1';
        return;
      }
      const xPct = axis === 'x' ? d * 7.5 : 0;
      const yPx = axis === 'y' ? d * 28 : 0;
      const zPx = -absD * 58;
      const scale = 1 - absD * 0.042;
      const opacity = Math.max(0, 1 - Math.pow(absD, 1.35) * 1.06);

      panel.style.transform = `perspective(1400px) translate3d(${xPct.toFixed(2)}%, ${yPx.toFixed(1)}px, ${zPx.toFixed(1)}px) scale(${scale.toFixed(4)})`;
      panel.style.opacity = opacity.toFixed(3);
      panel.style.zIndex = String(Math.round(15 - absD * 8));
      panel.style.pointerEvents = absD < 0.45 ? 'auto' : 'none';
    });

    // Continuously scrub the segmented pill indicator between tabs
    const indicator = root.querySelector<HTMLElement>('.seg-indicator');
    const aTab = tabs[Math.min(maxIdx, Math.floor(scrollFloat))];
    const bTab = tabs[Math.min(maxIdx, Math.ceil(scrollFloat))];
    if (indicator && aTab && bTab) {
      const t = scrollFloat - Math.floor(scrollFloat);
      const left = aTab.offsetLeft + (bTab.offsetLeft - aTab.offsetLeft) * t;
      const top = aTab.offsetTop + (bTab.offsetTop - aTab.offsetTop) * t;
      const width = aTab.offsetWidth + (bTab.offsetWidth - aTab.offsetWidth) * t;
      const height = aTab.offsetHeight + (bTab.offsetHeight - aTab.offsetHeight) * t;
      indicator.style.transition = 'none';
      indicator.style.width = `${width.toFixed(1)}px`;
      indicator.style.height = `${height.toFixed(1)}px`;
      indicator.style.transform = `translate(${left.toFixed(1)}px, ${top.toFixed(1)}px)`;
    }

    const nearest = Math.round(scrollFloat);
    if (nearest !== activeIdx) {
      activeIdx = nearest;
      tabs.forEach((t, i) => {
        t.setAttribute('aria-selected', String(i === nearest));
        t.setAttribute('tabindex', i === nearest ? '0' : '-1');
      });
    }
  };

  requestAnimationFrame(() => renderFloat(0));
  scroll(
    (progress: number) => {
      if (!window.matchMedia('(min-width: 1024px)').matches) return;
      const p = Math.max(0, Math.min(1, progress));
      renderFloat(p * (panels.length - 1));
    },
    { target: track, offset: ['start start', 'end end'] },
  );
};

// Defer continuous showcase wiring until after WAI-ARIA tabs create .seg-indicator
requestAnimationFrame(() => {
  initContinuousShowcase('.manager-track', '.manager-stage', 'manager', 'x');
  initContinuousShowcase('.keyviewer-track', '.hud-stage', 'keyviewer', 'y');
});

// 3e-diag. Interactive Spotlight Pan & Zoom on #diagnostics when hovering dock cards
const diagCinema = document.querySelector<HTMLElement>('.diag-cinema');
const diagDock = document.querySelector<HTMLElement>('[data-diag-dock]');
if (diagCinema && diagDock && finePointer && !reduceMotion) {
  const diagCards = Array.from(diagDock.querySelectorAll<HTMLElement>('[data-diag-focus]'));
  const focusDiag = (card: HTMLElement) => {
    const [dx = '50%', dy = '50%'] = (card.dataset.diagFocus || '50% 50%').split(' ');
    diagCinema.style.setProperty('--dx', dx);
    diagCinema.style.setProperty('--dy', dy);
    diagCinema.classList.add('is-focused');
  };
  const resetDiag = () => {
    diagCinema.classList.remove('is-focused');
  };
  diagCards.forEach((card) => {
    card.addEventListener('pointerenter', () => focusDiag(card));
    card.addEventListener('focusin', () => focusDiag(card));
  });
  diagDock.addEventListener('pointerleave', resetDiag);
  diagDock.addEventListener('focusout', resetDiag);
}

// 3e-rail. Minimal Floating Right-Edge Chapter Scrubber (only active inside #discover, #studio, #customize)
const chapterRail = document.querySelector<HTMLElement>('[data-chapter-rail]');
const railCount = chapterRail?.querySelector<HTMLElement>('[data-rail-count]');
const railDots = chapterRail?.querySelector<HTMLElement>('[data-rail-dots]');
if (
  chapterRail &&
  railCount &&
  railDots &&
  !reduceMotion &&
  window.matchMedia('(min-width: 1181px)').matches
) {
  chapterRail.removeAttribute('hidden');
  const railChapters = [
    { id: 'discover', track: document.querySelector<HTMLElement>('.discover-track'), count: 6 },
    { id: 'studio', track: document.querySelector<HTMLElement>('.studio-track'), count: 7 },
    { id: 'customize', track: document.querySelector<HTMLElement>('.customize-track'), count: 10 },
  ].filter((c): c is { id: string; track: HTMLElement; count: number } => Boolean(c.track));

  let currentRailChapterId = '';
  let currentDotBtns: HTMLButtonElement[] = [];

  const updateChapterRail = () => {
    const vh = window.innerHeight;
    let matched: (typeof railChapters)[number] | null = null;
    let progress = 0;

    for (const ch of railChapters) {
      const rect = ch.track.getBoundingClientRect();
      if (rect.top <= vh * 0.25 && rect.bottom >= vh * 0.75) {
        matched = ch;
        const scrollable = Math.max(1, ch.track.offsetHeight - vh);
        progress = Math.max(0, Math.min(1, -rect.top / scrollable));
        break;
      }
    }

    if (!matched) {
      chapterRail.classList.remove('is-visible');
      return;
    }

    chapterRail.classList.add('is-visible');
    if (matched.id !== currentRailChapterId) {
      currentRailChapterId = matched.id;
      railDots.innerHTML = '';
      currentDotBtns = [];
      const activeTrack = matched.track;
      const total = matched.count;
      for (let i = 0; i < total; i++) {
        const dot = document.createElement('button');
        dot.type = 'button';
        dot.className = 'chapter-rail__dot';
        dot.setAttribute('aria-label', `Jump to slide ${i + 1} of ${total}`);
        dot.addEventListener('click', () => {
          const rect = activeTrack.getBoundingClientRect();
          const trackTop = rect.top + window.scrollY;
          const scrollable = Math.max(1, activeTrack.offsetHeight - window.innerHeight);
          const ratio = total > 1 ? i / (total - 1) : 0;
          const targetY = trackTop + ratio * scrollable;
          if (lenis) lenis.scrollTo(targetY, { duration: 0.9 });
          else window.scrollTo({ top: targetY, behavior: 'smooth' });
        });
        railDots.appendChild(dot);
        currentDotBtns.push(dot);
      }
    }

    const activeStep = Math.min(matched.count - 1, Math.round(progress * (matched.count - 1)));
    railCount.textContent = `${String(activeStep + 1).padStart(2, '0')}/${String(matched.count).padStart(2, '0')}`;
    currentDotBtns.forEach((dot, i) => {
      if (i === activeStep) dot.setAttribute('aria-current', 'true');
      else dot.removeAttribute('aria-current');
    });
  };

  window.addEventListener('scroll', updateChapterRail, { passive: true });
  updateChapterRail();
}

// 3e3. Scroll-Driven Kinetic Luminous Beam + Monument Scale on BUILT FOR SCALE
const scaleHighlightEl = document.querySelector<HTMLElement>('.scale-highlight');
const scaleBeamEl = document.querySelector<HTMLElement>('[data-scale-beam]');
const scaleMonumentEl = document.querySelector<HTMLElement>('[data-scale-monument]');
if (!reduceMotion && scaleHighlightEl) {
  if (scaleBeamEl) {
    scroll(
      animate(
        scaleBeamEl,
        {
          opacity: [0, 0.9, 0.35],
          transform: [
            'translate(-50%, -50%) scaleX(0.18)',
            'translate(-50%, -50%) scaleX(1.06)',
            'translate(-50%, -50%) scaleX(0.72)',
          ],
        },
        { times: [0, 0.55, 1], ease: 'linear' },
      ),
      { target: scaleHighlightEl, offset: ['start 90%', 'end 20%'] },
    );
  }
  if (scaleMonumentEl) {
    scroll(
      animate(
        scaleMonumentEl,
        {
          transform: ['translateY(18px) scale(0.95)', 'translateY(0px) scale(1)'],
          letterSpacing: ['-0.02em', '-0.045em'],
        },
        { ease: 'linear' },
      ),
      { target: scaleHighlightEl, offset: ['start 92%', 'start 40%'] },
    );
  }
}
if (!reduceMotion) {
  const headings = document.querySelectorAll<HTMLElement>(
    '.section-head h2, .manager-top__copy h2, .cta-card h2',
  );
  headings.forEach((h2) => {
    if (h2.children.length > 0) return;
    const text = h2.textContent || '';
    h2.innerHTML = `<span class="line-mask"><span class="line-inner">${text}</span></span>`;
    const inner = h2.querySelector<HTMLElement>('.line-inner');
    if (!inner) return;
    inner.style.opacity = '0';
    inner.style.transform = 'translateY(105%) rotate(1deg)';
    inView(
      h2,
      () => {
        animate(
          inner,
          {
            opacity: [0, 1],
            transform: ['translateY(105%) rotate(1deg)', 'translateY(0%) rotate(0deg)'],
          },
          { duration: 0.85, ease: [0.16, 1, 0.3, 1] },
        );
      },
      { margin: '0px 0px -8% 0px' },
    );
  });
}

// 5. WAI-ARIA Showcases + Sticky Scroll Auto-Advance (#discover) + Manager Swipe
const repositionIndicators: Array<() => void> = [];
const showcaseActivators = new Map<string, (index: number, focus?: boolean) => void>();

document.querySelectorAll<HTMLElement>('[data-showcase]').forEach((root) => {
  const scope = root.getAttribute('data-showcase') || 'showcase';
  const control = root.querySelector<HTMLElement>('.seg-control');
  const tabs = Array.from(root.querySelectorAll<HTMLButtonElement>('[role="tab"]'));
  const panels = Array.from(root.querySelectorAll<HTMLElement>('[role="tabpanel"]'));

  let indicator: HTMLSpanElement | null = null;
  if (control) {
    indicator = document.createElement('span');
    indicator.className = 'seg-indicator';
    indicator.setAttribute('aria-hidden', 'true');
    control.prepend(indicator);
    control.setAttribute('data-ready', 'true');
  }

  const placeIndicator = (activeTab: HTMLButtonElement | undefined, instant = false) => {
    if (!indicator || !activeTab) return;
    if (instant) indicator.style.transition = 'none';
    indicator.style.width = `${activeTab.offsetWidth}px`;
    indicator.style.height = `${activeTab.offsetHeight}px`;
    indicator.style.transform = `translate(${activeTab.offsetLeft}px, ${activeTab.offsetTop}px)`;
    if (instant) {
      void indicator.offsetWidth;
      indicator.style.transition = '';
    }
  };

  tabs.forEach((tab, idx) => {
    const key = tab.getAttribute('data-tab') || String(idx);
    const tabId = `${scope}-tab-${key}`;
    const panelId = `${scope}-panel-${key}`;
    tab.id = tabId;
    tab.setAttribute('tabindex', tab.getAttribute('aria-selected') === 'true' ? '0' : '-1');
    const panel = panels.find((p) => p.getAttribute('data-panel') === key);
    if (panel) {
      panel.id = panelId;
      panel.setAttribute('aria-labelledby', tabId);
    }
  });

  const initial = tabs.find((t) => t.getAttribute('aria-selected') === 'true') || tabs[0];
  requestAnimationFrame(() => placeIndicator(initial, true));
  repositionIndicators.push(() => {
    const current = tabs.find((t) => t.getAttribute('aria-selected') === 'true');
    placeIndicator(current, true);
  });

  let activeIndex = Math.max(
    0,
    tabs.findIndex((t) => t.getAttribute('aria-selected') === 'true'),
  );

  const activate = (nextTab: HTMLButtonElement, shouldFocus = false, syncPipeline = true) => {
    const nextIdx = tabs.indexOf(nextTab);
    if (nextIdx === -1) return;
    const prevIdx = activeIndex;
    const isSame = nextIdx === activeIndex && nextTab.getAttribute('aria-selected') === 'true';
    activeIndex = nextIdx;

    const target = nextTab.getAttribute('data-tab');
    tabs.forEach((t) => {
      const active = t === nextTab;
      t.setAttribute('aria-selected', String(active));
      t.setAttribute('tabindex', active ? '0' : '-1');
    });
    placeIndicator(nextTab, false);
    if (control && control.scrollWidth > control.clientWidth) {
      nextTab.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    }
    if (!isSame) {
      const dir = nextIdx >= prevIdx ? 'next' : 'prev';
      panels.forEach((p) => {
        const match = p.getAttribute('data-panel') === target;
        if (match) {
          p.removeAttribute('hidden');
          if (scope === 'manager') p.dataset.dir = dir;
        } else {
          p.setAttribute('hidden', 'until-found');
        }
        p.classList.remove('is-entering');
        if (match) {
          void p.offsetWidth;
          p.classList.add('is-entering');
        }
      });
    }
    if (shouldFocus) nextTab.focus();

    if (syncPipeline && control && control.classList.contains('seg-control--pipeline')) {
      const fill = control.querySelector<HTMLElement>('.pipeline-fill');
      if (fill && tabs.length > 1) {
        fill.style.transform = `scaleX(${nextIdx / (tabs.length - 1)})`;
      }
    }
  };

  showcaseActivators.set(scope, (idx, focus = false) => {
    const clamped = Math.max(0, Math.min(tabs.length - 1, idx));
    if (tabs[clamped]) activate(tabs[clamped], focus, false);
  });

  panels.forEach((panel) => {
    panel.addEventListener('beforematch', () => {
      const key = panel.getAttribute('data-panel');
      const matchingTab = tabs.find((t) => t.getAttribute('data-tab') === key);
      if (matchingTab) activate(matchingTab, false);
    });
  });

  // Sticky chapter click-to-scroll sync on desktop (#discover & #studio)
  const chapterTrack =
    scope === 'discover'
      ? document.querySelector<HTMLElement>('.discover-track')
      : scope === 'studio'
        ? document.querySelector<HTMLElement>('.studio-track')
        : null;

  const scrollToChapterStep = (idx: number) => {
    if (!chapterTrack || !window.matchMedia('(min-width: 1024px)').matches || reduceMotion) return;
    const rect = chapterTrack.getBoundingClientRect();
    const trackTop = rect.top + window.scrollY;
    const scrollable = Math.max(1, chapterTrack.offsetHeight - window.innerHeight);
    const ratio =
      scope === 'studio'
        ? (idx + 0.38) / tabs.length
        : tabs.length > 1
          ? idx / (tabs.length - 1)
          : 0;
    const targetY = trackTop + Math.max(0, Math.min(1, ratio)) * scrollable;
    if (lenis) lenis.scrollTo(targetY, { duration: 0.95 });
    else window.scrollTo({ top: targetY, behavior: 'smooth' });
  };

  tabs.forEach((tab, idx) => {
    tab.addEventListener('click', () => {
      activate(tab);
      if (chapterTrack) scrollToChapterStep(idx);
    });
    tab.addEventListener('keydown', (event) => {
      if (event.key === 'ArrowRight') {
        event.preventDefault();
        const next = (idx + 1) % tabs.length;
        activate(tabs[next], true);
        if (chapterTrack) scrollToChapterStep(next);
      } else if (event.key === 'ArrowLeft') {
        event.preventDefault();
        const prev = (idx - 1 + tabs.length) % tabs.length;
        activate(tabs[prev], true);
        if (chapterTrack) scrollToChapterStep(prev);
      } else if (event.key === 'Home') {
        event.preventDefault();
        activate(tabs[0], true);
        if (chapterTrack) scrollToChapterStep(0);
      } else if (event.key === 'End') {
        event.preventDefault();
        activate(tabs[tabs.length - 1], true);
        if (chapterTrack) scrollToChapterStep(tabs.length - 1);
      }
    });
  });

  // Wire Manager horizontal swipe gesture
  if (scope === 'manager') {
    const swipeBox = root.querySelector<HTMLElement>('[data-swipe-showcase="manager"]');
    if (swipeBox) {
      let sx = 0;
      let sy = 0;
      swipeBox.addEventListener('pointerdown', (e) => {
        if ((e.target as HTMLElement).closest('button')) return;
        sx = e.clientX;
        sy = e.clientY;
      });
      swipeBox.addEventListener('pointerup', (e) => {
        if (!sx) return;
        const dx = e.clientX - sx;
        const dy = e.clientY - sy;
        sx = 0;
        if (Math.abs(dx) > 42 && Math.abs(dx) > Math.abs(dy) * 1.4) {
          const cur = tabs.findIndex((t) => t.getAttribute('aria-selected') === 'true');
          activate(tabs[(cur + (dx < 0 ? 1 : -1) + tabs.length) % tabs.length], false);
        }
      });
    }
  }
});

// Cinematic Vertical Accordion + Scroll-Driven Per-Step Slider Auto-Scrub for #studio
const studioTrack = document.querySelector<HTMLElement>('.studio-track');
const studioRoot = document.querySelector<HTMLElement>('[data-studio-accordion]');
if (studioRoot) {
  const accItems = Array.from(studioRoot.querySelectorAll<HTMLElement>('.studio-acc__item'));
  const accTriggers = Array.from(
    studioRoot.querySelectorAll<HTMLButtonElement>('.studio-acc__trigger'),
  );
  const studioSlides = Array.from(studioRoot.querySelectorAll<HTMLElement>('.studio-stage-slide'));
  let activeStudioStep = 0;

  const setStudioStep = (nextIdx: number, focus = false) => {
    const clamped = Math.max(0, Math.min(accItems.length - 1, nextIdx));
    activeStudioStep = clamped;
    accItems.forEach((item, i) => {
      const state = i < clamped ? 'past' : i === clamped ? 'active' : 'future';
      item.setAttribute('data-state', state);
      const trigger = item.querySelector<HTMLButtonElement>('.studio-acc__trigger');
      if (trigger) {
        trigger.setAttribute('aria-selected', String(i === clamped));
        trigger.setAttribute('tabindex', i === clamped ? '0' : '-1');
      }
      const bar = item.querySelector<HTMLElement>('.studio-acc__progress');
      if (bar && i !== clamped) {
        bar.style.transform = i < clamped ? 'scaleX(1)' : 'scaleX(0)';
      }
    });
    studioSlides.forEach((slide, i) => {
      slide.classList.toggle('is-active', i === clamped);
    });
    if (focus) accTriggers[clamped]?.focus();
  };

  const scrollToStudioStep = (idx: number) => {
    if (!studioTrack || !window.matchMedia('(min-width: 1024px)').matches || reduceMotion) return;
    const rect = studioTrack.getBoundingClientRect();
    const trackTop = rect.top + window.scrollY;
    const scrollable = Math.max(1, studioTrack.offsetHeight - window.innerHeight);
    const ratio = (idx + 0.35) / accItems.length;
    const targetY = trackTop + Math.max(0, Math.min(1, ratio)) * scrollable;
    if (lenis) lenis.scrollTo(targetY, { duration: 0.95 });
    else window.scrollTo({ top: targetY, behavior: 'smooth' });
  };

  accTriggers.forEach((trigger, idx) => {
    trigger.addEventListener('click', () => {
      setStudioStep(idx, false);
      scrollToStudioStep(idx);
    });
    trigger.addEventListener('keydown', (event) => {
      if (event.key === 'ArrowDown' || event.key === 'ArrowRight') {
        event.preventDefault();
        const next = (idx + 1) % accTriggers.length;
        setStudioStep(next, true);
        scrollToStudioStep(next);
      } else if (event.key === 'ArrowUp' || event.key === 'ArrowLeft') {
        event.preventDefault();
        const prev = (idx - 1 + accTriggers.length) % accTriggers.length;
        setStudioStep(prev, true);
        scrollToStudioStep(prev);
      }
    });
  });

  if (!reduceMotion && studioTrack && window.matchMedia('(min-width: 1024px)').matches) {
    scroll(
      (progress: number) => {
        if (!window.matchMedia('(min-width: 1024px)').matches) return;
        const p = Math.max(0, Math.min(0.9999, progress));
        const total = accItems.length;
        const stepFloat = p * total;
        const step = Math.min(total - 1, Math.floor(stepFloat));
        const localProgress = stepFloat - step;

        if (step !== activeStudioStep) {
          setStudioStep(step, false);
        }

        const activeBar = accItems[step]?.querySelector<HTMLElement>('.studio-acc__progress');
        if (activeBar) {
          activeBar.style.transform = `scaleX(${Math.max(0, Math.min(1, localProgress)).toFixed(3)})`;
        }

        const activeStage = studioSlides[step]?.querySelector<HTMLElement>('[data-compare]');
        if (
          activeStage &&
          activeStage.dataset.interacted !== 'true' &&
          !activeStage.classList.contains('is-dragging')
        ) {
          const pos = 84 - localProgress * 68;
          const clamped = Math.max(14, Math.min(86, pos));
          activeStage.style.setProperty('--pos', `${clamped.toFixed(2)}%`);
          const range = activeStage.querySelector<HTMLInputElement>('.compare-range');
          if (range) range.value = String(Math.round(clamped));
        }
      },
      { target: studioTrack, offset: ['start start', 'end end'] },
    );
  }

  setStudioStep(0, false);
}

// Immersive Scroll-Driven 3D Layered Showcase (#customize: 4 themes + 4 languages, continuous depth)
const customizeTrack = document.querySelector<HTMLElement>('.customize-track');
const lainDeck = document.querySelector<HTMLElement>('[data-lain-deck]');
if (lainDeck) {
  const cards = Array.from(lainDeck.querySelectorAll<HTMLElement>('.lain-card'));
  const titleEl = document.querySelector<HTMLElement>('#customize [data-deck-title]');
  const flagJumpBtns = Array.from(
    document.querySelectorAll<HTMLButtonElement>('[data-globe-jump]'),
  );
  const stageEl = lainDeck.querySelector<HTMLElement>('[data-lain-stage]');
  let activeDeckIdx = 0;

  const updateDeckTitle = (nextIdx: number) => {
    const clamped = Math.max(0, Math.min(cards.length - 1, nextIdx));
    activeDeckIdx = clamped;
    const activeCard = cards[clamped];
    if (titleEl && activeCard?.dataset.label) {
      titleEl.textContent = activeCard.dataset.label;
    }
    flagJumpBtns.forEach((btn) => {
      const targetIdx = Number(btn.dataset.globeJump);
      btn.setAttribute('aria-selected', String(targetIdx === clamped));
    });
  };

  const setDeckIdxDiscrete = (nextIdx: number) => {
    const clamped = Math.max(0, Math.min(cards.length - 1, nextIdx));
    cards.forEach((card, i) => {
      card.style.transition = '';
      card.style.transform = '';
      card.style.opacity = '';
      card.style.filter = '';
      card.style.zIndex = '';
      card.style.pointerEvents = '';
      const diff = i - clamped;
      const rel = diff <= -2 ? -2 : diff >= 2 ? 2 : diff;
      card.setAttribute('data-rel', String(rel));
    });
    updateDeckTitle(clamped);
  };

  const renderContinuousLayers = (scrollFloat: number) => {
    cards.forEach((card, i) => {
      const d = i - scrollFloat;
      const absD = Math.abs(d);
      card.style.transition = 'none';
      if (absD > 2.3) {
        card.style.opacity = '0';
        card.style.pointerEvents = 'none';
        card.style.zIndex = '1';
        return;
      }
      // True Inside-Globe Concave Dimension: center sits DEEPER back (-340px), sides wrap FORWARD around the viewer!
      const rad = (d * 34 * Math.PI) / 180;
      const xPct = Math.sin(rad) * 140;
      const zPx = -340 + (1 - Math.cos(rad)) * 420;
      const rotY = d * -28;
      const scale = Math.min(0.96, 0.84 + absD * 0.06);
      const opacity = Math.max(0, 1 - absD * 0.34);
      const blurPx = absD < 0.12 ? 0 : Math.min(3.2, (absD - 0.12) * 1.45);
      const zIndex = Math.round(25 - absD * 6);
      const diff = Math.round(d);
      const rel = diff <= -2 ? -2 : diff >= 2 ? 2 : diff;

      card.setAttribute('data-rel', String(rel));
      card.style.transform = `translate3d(${xPct.toFixed(2)}%, 0, ${zPx.toFixed(1)}px) rotateY(${rotY.toFixed(2)}deg) scale(${scale.toFixed(3)})`;
      card.style.opacity = opacity.toFixed(3);
      card.style.filter = blurPx === 0 ? 'none' : `blur(${blurPx.toFixed(2)}px)`;
      card.style.zIndex = String(zIndex);
      card.style.pointerEvents = absD < 1.35 ? 'auto' : 'none';
    });
    updateDeckTitle(Math.round(scrollFloat));
  };

  const scrollToDeckIdx = (idx: number) => {
    if (!customizeTrack || !window.matchMedia('(min-width: 1024px)').matches || reduceMotion)
      return;
    const rect = customizeTrack.getBoundingClientRect();
    const trackTop = rect.top + window.scrollY;
    const scrollable = Math.max(1, customizeTrack.offsetHeight - window.innerHeight);
    const ratio = cards.length > 1 ? idx / (cards.length - 1) : 0;
    const targetY = trackTop + Math.max(0, Math.min(1, ratio)) * scrollable;
    if (lenis) lenis.scrollTo(targetY, { duration: 0.9 });
    else window.scrollTo({ top: targetY, behavior: 'smooth' });
  };

  flagJumpBtns.forEach((btn) => {
    btn.addEventListener('click', () => {
      const idx = Number(btn.dataset.globeJump);
      if (window.matchMedia('(min-width: 1024px)').matches && !reduceMotion) {
        scrollToDeckIdx(idx);
      } else {
        setDeckIdxDiscrete(idx);
      }
    });
  });

  // Clicking adjacent angled 3D background layers glides them forward to center
  cards.forEach((card, idx) => {
    card.addEventListener(
      'click',
      (e) => {
        if (idx !== activeDeckIdx) {
          e.preventDefault();
          e.stopPropagation();
          if (window.matchMedia('(min-width: 1024px)').matches && !reduceMotion) {
            scrollToDeckIdx(idx);
          } else {
            setDeckIdxDiscrete(idx);
          }
        }
      },
      true,
    );
  });

  // Horizontal swipe gesture for mobile/touch
  if (stageEl) {
    let sx = 0;
    let sy = 0;
    stageEl.addEventListener('pointerdown', (e) => {
      sx = e.clientX;
      sy = e.clientY;
    });
    stageEl.addEventListener('pointerup', (e) => {
      if (!sx) return;
      const dx = e.clientX - sx;
      const dy = e.clientY - sy;
      sx = 0;
      if (Math.abs(dx) > 40 && Math.abs(dx) > Math.abs(dy) * 1.4) {
        const next = (activeDeckIdx + (dx < 0 ? 1 : -1) + cards.length) % cards.length;
        if (window.matchMedia('(min-width: 1024px)').matches && !reduceMotion) {
          scrollToDeckIdx(next);
        } else {
          setDeckIdxDiscrete(next);
        }
      }
    });
  }

  if (!reduceMotion && customizeTrack && window.matchMedia('(min-width: 1024px)').matches) {
    renderContinuousLayers(0);
    scroll(
      (progress: number) => {
        if (!window.matchMedia('(min-width: 1024px)').matches) return;
        const p = Math.max(0, Math.min(1, progress));
        renderContinuousLayers(p * (cards.length - 1));
      },
      { target: customizeTrack, offset: ['start start', 'end end'] },
    );
  } else {
    setDeckIdxDiscrete(0);
  }
}

window.addEventListener('resize', () => {
  repositionIndicators.forEach((fn) => fn());
});

// 6. Continuous scroll-driven Entrance & Exit transitions for every section + choreographed moments
const revealEls = document.querySelectorAll<HTMLElement>('[data-reveal]');
if (!reduceMotion) {
  // Keep curtain reveal triggered when section enters viewport
  revealEls.forEach((el) => {
    inView(
      el,
      () => {
        el.setAttribute('data-reveal', 'in');
        repositionIndicators.forEach((fn) => fn());
      },
      { margin: '0px 0px -6% 0px' },
    );
  });

  // Smooth continuous Entrance (enter bottom) -> Active (crisp 1.0) -> Exit (recede top)
  // Exclude sticky chapters (#discover, #manager, #studio, #customize) and sticky stacking deck (#care) so transform never breaks position:sticky
  const flowSections = document.querySelectorAll<HTMLElement>(
    '.benefits-band, .setup-strip, section.band:not(#discover):not(#manager):not(.band--studio):not(#keyviewer):not(.band--customize):not(#care)',
  );
  flowSections.forEach((section) => {
    const inner = section.querySelector<HTMLElement>(':scope > .wrap');
    if (!inner) return;
    scroll(
      animate(
        inner,
        {
          opacity: [0.18, 1, 1, 0.28],
          transform: [
            'translateY(34px) scale(0.978)',
            'translateY(0px) scale(1)',
            'translateY(0px) scale(1)',
            'translateY(-24px) scale(0.986)',
          ],
        },
        { times: [0, 0.22, 0.78, 1], ease: 'linear' },
      ),
      {
        target: section,
        offset: ['start 96%', 'end 4%'],
      },
    );
  });

  // Sticky chapters (#studio & #customize): gentle entrance before pin + graceful exit after unpin
  const stickyChapters: Array<{ track: string; target: string }> = [
    { track: '.studio-track', target: '.studio-sticky > .wrap' },
    { track: '.customize-track', target: '.customize-sticky > .wrap' },
  ];
  stickyChapters.forEach(({ track, target }) => {
    const trackEl = document.querySelector<HTMLElement>(track);
    const wrapEl = document.querySelector<HTMLElement>(target);
    if (!trackEl || !wrapEl) return;
    scroll(
      animate(
        wrapEl,
        {
          opacity: [0.2, 1, 1, 0.3],
          transform: [
            'translateY(30px) scale(0.98)',
            'translateY(0px) scale(1)',
            'translateY(0px) scale(1)',
            'translateY(-22px) scale(0.988)',
          ],
        },
        { times: [0, 0.1, 0.9, 1], ease: 'linear' },
      ),
      {
        target: trackEl,
        offset: ['start 92%', 'end 10%'],
      },
    );
  });

  // Footer: smooth entrance only (stays 100% solid at bottom of page)
  const footerWrap = document.querySelector<HTMLElement>('.site-footer > .wrap');
  const footerEl = document.querySelector<HTMLElement>('.site-footer');
  if (footerEl && footerWrap) {
    scroll(
      animate(footerWrap, {
        opacity: [0.22, 1],
        transform: ['translateY(28px) scale(0.985)', 'translateY(0px) scale(1)'],
      }),
      { target: footerEl, offset: ['start 95%', 'start 55%'] },
    );
  }

  // Ko-fi card playful shy peek-a-boo via pure CSS keyframes (zero inline transform lock so :hover un-crumple lift works 100%)
  const kofiCard = document.querySelector<HTMLElement>('[data-kofi-peek]');
  if (kofiCard) {
    kofiCard.classList.add('is-kofi-waiting');
    inView(
      kofiCard,
      () => {
        kofiCard.classList.remove('is-kofi-waiting');
        kofiCard.classList.add('is-kofi-peeking');
        kofiCard.addEventListener(
          'animationend',
          (ev) => {
            if (ev.target === kofiCard) kofiCard.classList.remove('is-kofi-peeking');
          },
          { once: true },
        );
      },
      { margin: '0px 0px -10% 0px' },
    );
  }

  // #care: Stay22-inspired cinematic sticky stacking deck + slow scroll zoom-in on full-bleed images
  const careCards = Array.from(
    document.querySelectorAll<HTMLElement>('[data-care-stack] .care-stack__card'),
  );
  if (careCards.length > 0 && window.matchMedia('(min-width: 1024px)').matches) {
    careCards.forEach((card, idx) => {
      // Slow cinematic zoom-in on each card's full-bleed screenshot while scrolling (top-anchored so zero header crop)
      const img = card.querySelector<HTMLImageElement>('.care-stack__shot img');
      if (img) {
        scroll(
          animate(
            img,
            {
              transform: ['scale(1)', 'scale(1.022)'],
            },
            { ease: 'linear' },
          ),
          { target: card, offset: ['start 95%', 'end 15%'] },
        );
      }

      // Deeper cinematic recession as the next card rises over this card (composite-only transform + opacity scrim)
      const nextCard = careCards[idx + 1];
      if (!nextCard) return;
      scroll(
        (progress: number) => {
          const p = Math.max(0, Math.min(1, progress));
          const y = (-8 * p).toFixed(2);
          const sc = (1 - 0.09 * p).toFixed(4);
          card.style.transform = `translateY(${y}px) scale(${sc})`;
          card.style.setProperty('--care-dim', (0.56 * p).toFixed(3));
        },
        { target: nextCard, offset: ['start 96%', 'start 22%'] },
      );
    });
  }

  // #diagnostics: Cascade health check items on viewport entry
  const healthList = document.querySelector<HTMLElement>('.points--health');
  if (healthList) {
    const items = healthList.querySelectorAll<HTMLElement>('li');
    inView(
      healthList,
      () => {
        animate(
          items,
          { opacity: [0, 1], transform: ['translateX(-12px)', 'translateX(0px)'] },
          { duration: 0.65, delay: stagger(0.09), ease: [0.22, 1, 0.36, 1] },
        );
      },
      { margin: '0px 0px -10% 0px' },
    );
  }

  // #extensions: Live SVG architectural connector draw + 2 bottom cards settle
  const extConnector = document.querySelector<SVGPathElement>('.ext-connector path');
  const extPair = document.querySelector<HTMLElement>('.ext-pair');
  if (extConnector && extPair) {
    const len = extConnector.getTotalLength();
    extConnector.style.strokeDasharray = `${len}`;
    extConnector.style.strokeDashoffset = `${len}`;

    scroll(
      (progress: number) => {
        const clamped = Math.max(0, Math.min(1, progress));
        extConnector.style.strokeDashoffset = `${(len * (1 - clamped)).toFixed(1)}`;
      },
      { target: extPair, offset: ['start 92%', 'start 52%'] },
    );

    const extCards = extPair.querySelectorAll<HTMLElement>('.ext-card');
    inView(
      extPair,
      () => {
        animate(
          extCards,
          {
            opacity: [0, 1],
            transform: ['translateY(22px) scale(0.985)', 'translateY(0px) scale(1)'],
          },
          { duration: 0.75, delay: stagger(0.12), ease: [0.22, 1, 0.36, 1] },
        );
      },
      { margin: '0px 0px -10% 0px' },
    );
  }

  // #manager: 6-card Bento Spotlight staggered right-to-left blur-to-sharp reveal + central zipper spine draw (desktop >=1024px)
  if (window.matchMedia('(min-width: 1024px)').matches) {
    const bentoWrap = document.querySelector<HTMLElement>('.bento-zipper-wrap');
    const zipperPath = document.querySelector<SVGPathElement>('[data-zipper-path]');
    if (bentoWrap && zipperPath) {
      const zLen = zipperPath.getTotalLength();
      zipperPath.style.strokeDasharray = `${zLen}`;
      zipperPath.style.strokeDashoffset = `${zLen}`;
      scroll(
        (progress: number) => {
          const clamped = Math.max(0, Math.min(1, progress));
          zipperPath.style.strokeDashoffset = `${(zLen * (1 - clamped)).toFixed(1)}`;
        },
        { target: bentoWrap, offset: ['start 84%', 'end 52%'] },
      );
    }

    const bentoGrid = document.querySelector<HTMLElement>('.bento-grid');
    if (bentoGrid) {
      const bentoCards = Array.from(bentoGrid.querySelectorAll<HTMLElement>('.bento-card'));
      bentoCards.forEach((c) => {
        c.style.opacity = '0';
        c.style.transform = 'translateY(28px) scale(0.97)';
      });
      inView(
        bentoGrid,
        () => {
          animate(
            bentoCards,
            {
              opacity: [0, 1],
              transform: ['translateY(28px) scale(0.97)', 'translateY(0px) scale(1)'],
            },
            { duration: 0.72, delay: stagger(0.09), ease: [0.22, 1, 0.36, 1] },
          );
        },
        { margin: '0px 0px -10% 0px' },
      );
    }

    // #collections & #history: opposing scroll parallax for subtle Z-depth
    const pairBlocks = Array.from(
      document.querySelectorAll<HTMLElement>('#collections .pair-block'),
    );
    if (pairBlocks.length === 2) {
      scroll(animate(pairBlocks[0], { transform: ['translateY(16px)', 'translateY(-16px)'] }), {
        target: pairBlocks[0],
        offset: ['start end', 'end start'],
      });
      scroll(animate(pairBlocks[1], { transform: ['translateY(-16px)', 'translateY(16px)'] }), {
        target: pairBlocks[1],
        offset: ['start end', 'end start'],
      });
    }
  }

  // #keyviewer: 1-shot auto-press mechanical keycap sequence when entering view
  const keyviewerSection = document.getElementById('keyviewer');
  if (keyviewerSection) {
    inView(
      keyviewerSection,
      () => {
        const kbds = Array.from(
          keyviewerSection.querySelectorAll<HTMLElement>('[role="tabpanel"]:not([hidden]) .kbd'),
        );
        kbds.forEach((kbd, i) => {
          setTimeout(
            () => {
              kbd.classList.add('is-auto-pressed');
              setTimeout(() => kbd.classList.remove('is-auto-pressed'), 280);
            },
            320 + i * 260,
          );
        });
      },
      { margin: '0px 0px -18% 0px' },
    );
  }

  // #faq: Swiss editorial hairline sweep across all 12 items
  const faqList = document.querySelector<HTMLElement>('.faq-list');
  if (faqList) {
    inView(faqList, () => faqList.classList.add('is-swept'), { margin: '0px 0px -10% 0px' });
  }
} else {
  revealEls.forEach((el) => el.setAttribute('data-reveal', 'in'));
  document.querySelector('.faq-list')?.classList.add('is-swept');
}

// 7. In-page Inspector Lightbox (zoom 1x <-> 1.8x + pan + Prev/Next + Lenis pause)
const lightbox = document.getElementById('shot-lightbox') as HTMLDialogElement | null;
const lbViewport = document.getElementById('lightbox-viewport');
const lbImg = document.getElementById('lightbox-img') as HTMLImageElement | null;
const lbCaption = document.getElementById('lightbox-caption');
const lbPrev = document.getElementById('lightbox-prev');
const lbNext = document.getElementById('lightbox-next');
const lbZoom = document.getElementById('lightbox-zoom');
const lbClose = document.getElementById('lightbox-close');

if (lightbox && lbViewport && lbImg && lbCaption && lbClose) {
  const allShotLinks = Array.from(document.querySelectorAll<HTMLAnchorElement>('a[data-lightbox]'));
  let activeLbIdx = -1;
  let isZoomed = false;

  const setZoom = (next: boolean) => {
    isZoomed = next;
    lbViewport.classList.toggle('is-zoomed', isZoomed);
    if (!isZoomed) lbImg.style.transformOrigin = '50% 50%';
    if (lbZoom) {
      lbZoom.setAttribute('aria-pressed', String(isZoomed));
      lbZoom.textContent = isZoomed ? '1.8× Zoom' : '1× Zoom';
    }
  };

  const closeLightbox = () => {
    setZoom(false);
    lightbox.close();
    lenis?.start();
  };

  const openShotAt = (idx: number) => {
    const visibleLinks = allShotLinks.filter((l) => !l.closest('[hidden]'));
    if (visibleLinks.length === 0) return;
    activeLbIdx = (idx + visibleLinks.length) % visibleLinks.length;
    const link = visibleLinks[activeLbIdx];
    const img =
      link.querySelector<HTMLImageElement>('img.hero-slide.is-active') ||
      link.querySelector<HTMLImageElement>('img');
    setZoom(false);
    lbImg.src = link.getAttribute('href') || '';
    lbImg.alt = img?.getAttribute('alt') || '';
    lbCaption.textContent = img?.getAttribute('alt') || '';
    if (!lightbox.open) {
      lenis?.stop();
      lightbox.showModal();
    }
  };

  allShotLinks.forEach((link) => {
    link.addEventListener('click', (event) => {
      event.preventDefault();
      const visibleLinks = allShotLinks.filter((l) => !l.closest('[hidden]'));
      const idx = visibleLinks.indexOf(link);
      openShotAt(idx >= 0 ? idx : 0);
    });
  });

  lbPrev?.addEventListener('click', () => openShotAt(activeLbIdx - 1));
  lbNext?.addEventListener('click', () => openShotAt(activeLbIdx + 1));
  lbZoom?.addEventListener('click', () => setZoom(!isZoomed));
  lbViewport.addEventListener('click', (e) => {
    const rect = lbViewport.getBoundingClientRect();
    const px = ((e.clientX - rect.left) / rect.width) * 100;
    const py = ((e.clientY - rect.top) / rect.height) * 100;
    lbImg.style.transformOrigin = `${px.toFixed(1)}% ${py.toFixed(1)}%`;
    setZoom(!isZoomed);
  });
  lbViewport.addEventListener('pointermove', (e) => {
    if (!isZoomed) return;
    const rect = lbViewport.getBoundingClientRect();
    const px = Math.max(0, Math.min(100, ((e.clientX - rect.left) / rect.width) * 100));
    const py = Math.max(0, Math.min(100, ((e.clientY - rect.top) / rect.height) * 100));
    lbImg.style.transformOrigin = `${px.toFixed(1)}% ${py.toFixed(1)}%`;
  });
  lightbox.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowRight') {
      e.preventDefault();
      openShotAt(activeLbIdx + 1);
    } else if (e.key === 'ArrowLeft') {
      e.preventDefault();
      openShotAt(activeLbIdx - 1);
    }
  });
  lightbox.addEventListener('close', () => lenis?.start());
  lbClose.addEventListener('click', closeLightbox);
  lightbox.addEventListener('click', (event) => {
    if (event.target === lightbox) closeLightbox();
  });
}

// 8. Hero autoplay slideshow + horizontal swipe
document.querySelectorAll<HTMLElement>('[data-hero-slideshow]').forEach((root) => {
  const tabs = Array.from(root.querySelectorAll<HTMLButtonElement>('.pillar-tab'));
  const slides = Array.from(root.querySelectorAll<HTMLImageElement>('.hero-slide'));
  const lbLink = root.querySelector<HTMLAnchorElement>('[data-hero-lightbox]');
  const credit = root.querySelector<HTMLElement>('[data-hero-credit]');
  if (tabs.length === 0 || slides.length === 0) return;

  let current = 0;

  const syncSlide = (nextIdx: number, restartBar = true) => {
    current = (nextIdx + slides.length) % slides.length;
    tabs.forEach((tab, i) => {
      const active = i === current;
      tab.setAttribute('aria-selected', String(active));
      tab.setAttribute('tabindex', active ? '0' : '-1');
      const bar = tab.querySelector<HTMLElement>('.pillar-progress');
      if (bar) {
        bar.classList.remove('is-running');
        if (active && !reduceMotion && restartBar) {
          void bar.offsetWidth;
          bar.classList.add('is-running');
        }
      }
    });
    slides.forEach((img, i) => img.classList.toggle('is-active', i === current));
    const activeImg = slides[current];
    if (lbLink && activeImg) {
      lbLink.setAttribute('href', activeImg.getAttribute('src') || '');
      const label = tabs[current]?.querySelector('strong')?.textContent || 'EMMM';
      lbLink.setAttribute('aria-label', `Open full-size ${label} screenshot`);
    }
    if (credit) credit.classList.toggle('is-hidden', current !== 0);
  };

  tabs.forEach((tab, idx) => {
    const bar = tab.querySelector('.pillar-progress');
    bar?.addEventListener('animationend', () => {
      if (idx === current && !reduceMotion) syncSlide(current + 1);
    });
    tab.addEventListener('click', () => syncSlide(idx));
    tab.addEventListener('keydown', (event) => {
      if (event.key === 'ArrowRight') {
        event.preventDefault();
        syncSlide(current + 1);
        tabs[current].focus();
      } else if (event.key === 'ArrowLeft') {
        event.preventDefault();
        syncSlide(current - 1);
        tabs[current].focus();
      }
    });
  });

  const heroTrack = root.querySelector<HTMLElement>('.hero-stage');
  if (heroTrack) {
    let sx = 0;
    let sy = 0;
    heroTrack.addEventListener('pointerdown', (e) => {
      sx = e.clientX;
      sy = e.clientY;
    });
    heroTrack.addEventListener('pointerup', (e) => {
      if (!sx) return;
      const dx = e.clientX - sx;
      const dy = e.clientY - sy;
      sx = 0;
      if (Math.abs(dx) > 42 && Math.abs(dx) > Math.abs(dy) * 1.4) {
        syncSlide(dx < 0 ? current + 1 : current - 1);
      }
    });
  }

  syncSlide(0);
});

// 9. Scroll-Driven Auto-Scrub Before/After Sliders + Motion Spring Drag + Quick-Snap HUD
document.querySelectorAll<HTMLElement>('[data-compare]').forEach((stage) => {
  const range = stage.querySelector<HTMLInputElement>('.compare-range');
  if (!range) return;

  let currentPos = Number(range.value) || 48;
  let activeAnim: ReturnType<typeof animate> | null = null;
  let isDragging = false;

  const applyPos = (val: number) => {
    const clamped = Math.max(8, Math.min(92, val));
    currentPos = clamped;
    stage.style.setProperty('--pos', `${clamped.toFixed(2)}%`);
    range.value = String(Math.round(clamped));
  };

  const glideTo = (next: number) => {
    const target = Math.max(8, Math.min(92, next));
    activeAnim?.stop();
    if (reduceMotion) {
      applyPos(target);
      return;
    }
    activeAnim = animate(currentPos, target, {
      type: 'spring',
      visualDuration: 0.62,
      bounce: 0.08,
      onUpdate: (latest) => applyPos(latest),
    });
  };

  // Floating Quick-Snap HUD (Before / 50% / After)
  const hud = document.createElement('div');
  hud.className = 'compare-hud';
  hud.setAttribute('aria-label', 'Quick compare positions');
  [
    { label: 'Before', val: 86 },
    { label: '50%', val: 50 },
    { label: 'After', val: 14 },
  ].forEach(({ label, val }) => {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'compare-hud__btn';
    btn.textContent = label;
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      stage.dataset.interacted = 'true';
      glideTo(val);
    });
    hud.appendChild(btn);
  });
  stage.appendChild(hud);

  const posFromPointer = (clientX: number) => {
    const rect = stage.getBoundingClientRect();
    return ((clientX - rect.left) / rect.width) * 100;
  };

  range.addEventListener('pointerdown', (e) => {
    stage.dataset.interacted = 'true';
    isDragging = true;
    stage.classList.add('is-dragging');
    activeAnim?.stop();
    try {
      range.setPointerCapture(e.pointerId);
    } catch {
      // ignore if unsupported
    }
    glideTo(posFromPointer(e.clientX));
  });

  range.addEventListener('pointermove', (e) => {
    if (!isDragging) return;
    activeAnim?.stop();
    applyPos(posFromPointer(e.clientX));
  });

  const endDrag = () => {
    if (!isDragging) return;
    isDragging = false;
    stage.classList.remove('is-dragging');
  };
  range.addEventListener('pointerup', endDrag);
  range.addEventListener('pointercancel', endDrag);

  range.addEventListener('dblclick', () => {
    stage.dataset.interacted = 'true';
    glideTo(50);
  });

  range.addEventListener('input', () => {
    if (isDragging) return;
    stage.dataset.interacted = 'true';
    glideTo(Number(range.value));
  });

  // Scroll-driven auto-scrub for standalone compare stages (#customize); #studio is scrubbed per-step by studioTrack
  if (!reduceMotion && !stage.closest('.studio-track')) {
    scroll(
      (progress: number) => {
        if (stage.dataset.interacted === 'true' || isDragging) return;
        const p = Math.max(0, Math.min(1, progress));
        // Smooth curve: 0 -> 78%, 0.55 -> 22%, 1.0 -> 48%
        const val = p < 0.55 ? 78 - (p / 0.55) * 56 : 22 + ((p - 0.55) / 0.45) * 26;
        applyPos(val);
      },
      { target: stage, offset: ['start 88%', 'center 42%'] },
    );
  }

  applyPos(currentPos);
});

// Pause off-screen ambient blur aura to save GPU when scrolled away from Manifesto
const auraRing = document.querySelector<HTMLElement>('.benefits-aura__ring');
const benefitsBand = document.querySelector<HTMLElement>('.benefits-band');
if (auraRing && benefitsBand && !reduceMotion && 'IntersectionObserver' in window) {
  const auraObs = new IntersectionObserver(
    (entries) => {
      const visible = entries[0]?.isIntersecting ?? false;
      auraRing.classList.toggle('is-paused', !visible);
    },
    { rootMargin: '120px 0px' },
  );
  auraObs.observe(benefitsBand);
}

// 10. Pointer-reactive 1px anodized specular rim + Magnetic Spring Buttons + Studio Key-Light Drift
if (!reduceMotion && finePointer) {
  document.querySelectorAll<HTMLElement>('[data-specular]').forEach((el) => {
    let rect: DOMRect | null = null;
    el.addEventListener('pointerenter', () => {
      rect = el.getBoundingClientRect();
    });
    el.addEventListener('pointerleave', () => {
      rect = null;
    });
    el.addEventListener('pointermove', (e) => {
      if (!rect) rect = el.getBoundingClientRect();
      el.style.setProperty('--mx', `${(e.clientX - rect.left).toFixed(1)}px`);
      el.style.setProperty('--my', `${(e.clientY - rect.top).toFixed(1)}px`);
    });
  });

  // Subtle magnetic pull (±5px spring) on primary CTAs & Lightbox controls
  const magneticEls = document.querySelectorAll<HTMLElement>(
    '.hero__actions .btn--primary, .cta-card .btn--primary, .btn--support, .lightbox__btn',
  );
  magneticEls.forEach((btn) => {
    let springAnim: ReturnType<typeof animate> | null = null;
    let rect: DOMRect | null = null;
    btn.addEventListener('pointerenter', () => {
      rect = btn.getBoundingClientRect();
    });
    btn.addEventListener('pointermove', (e) => {
      if (!rect) rect = btn.getBoundingClientRect();
      const dx = ((e.clientX - rect.left) / rect.width - 0.5) * 9;
      const dy = ((e.clientY - rect.top) / rect.height - 0.5) * 6;
      springAnim?.stop();
      btn.style.transform = `translate(${dx.toFixed(1)}px, ${dy.toFixed(1)}px)`;
    });
    btn.addEventListener('pointerleave', () => {
      rect = null;
      springAnim?.stop();
      springAnim = animate(
        btn,
        { transform: 'translate(0px, 0px)' },
        { type: 'spring', visualDuration: 0.45, bounce: 0.2 },
      );
    });
  });

  // Ambient slow-lerp studio key-light drift on Hero & CTA card
  const lightZones = document.querySelectorAll<HTMLElement>('.hero, .cta-card');
  lightZones.forEach((zone) => {
    let tx = 50;
    let ty = 30;
    let cx = 50;
    let cy = 30;
    let ticking = false;
    let rect: DOMRect | null = null;

    const tick = () => {
      cx += (tx - cx) * 0.06;
      cy += (ty - cy) * 0.06;
      zone.style.setProperty('--lx', `${cx.toFixed(2)}%`);
      zone.style.setProperty('--ly', `${cy.toFixed(2)}%`);
      if (Math.abs(tx - cx) > 0.08 || Math.abs(ty - cy) > 0.08) {
        requestAnimationFrame(tick);
      } else {
        ticking = false;
      }
    };

    zone.addEventListener('pointerenter', () => {
      rect = zone.getBoundingClientRect();
    });
    zone.addEventListener('pointerleave', () => {
      rect = null;
    });
    zone.addEventListener('pointermove', (e) => {
      if (!rect) rect = zone.getBoundingClientRect();
      tx = Math.max(15, Math.min(85, ((e.clientX - rect.left) / rect.width) * 100));
      ty = Math.max(10, Math.min(75, ((e.clientY - rect.top) / rect.height) * 100));
      if (!ticking) {
        ticking = true;
        requestAnimationFrame(tick);
      }
    });
  });
}

// 11. Pressable mechanical keycaps feedback
document.querySelectorAll<HTMLElement>('.kbd').forEach((kbd) => {
  kbd.addEventListener('click', () => {
    kbd.classList.remove('is-pressed');
    void kbd.offsetWidth;
    kbd.classList.add('is-pressed');
    const row = kbd.closest('li');
    if (row) {
      row.classList.remove('is-pinged');
      void row.offsetWidth;
      row.classList.add('is-pinged');
    }
  });
});

// 12. Sticky navbar active section scroll-spy
const navLinks = Array.from(
  document.querySelectorAll<HTMLAnchorElement>('.site-nav__links a[href^="#"]'),
);
const trackedSections = navLinks
  .map((link) => {
    const id = link.getAttribute('href')?.slice(1);
    const section = id ? document.getElementById(id) : null;
    return section ? { link, section } : null;
  })
  .filter((item): item is { link: HTMLAnchorElement; section: HTMLElement } => item !== null);

if (trackedSections.length > 0 && 'IntersectionObserver' in window) {
  const setCurrentNav = (activeId: string) => {
    navLinks.forEach((link) => {
      const match = link.getAttribute('href') === `#${activeId}`;
      if (match) link.setAttribute('aria-current', 'true');
      else link.removeAttribute('aria-current');
    });
  };

  const spyObserver = new IntersectionObserver(
    (entries) => {
      const visible = entries
        .filter((e) => e.isIntersecting)
        .sort((a, b) => b.intersectionRatio - a.intersectionRatio);
      if (visible[0]?.target?.id) {
        setCurrentNav(visible[0].target.id);
      }
    },
    { rootMargin: '-28% 0px -56% 0px', threshold: [0.05, 0.25, 0.5] },
  );
  trackedSections.forEach(({ section }) => spyObserver.observe(section));
}
