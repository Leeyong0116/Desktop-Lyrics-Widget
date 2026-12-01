// Spotify Liquid Lyrics — Frontend Renderer & 60/120fps Sing-Along Animation Engine
(() => {
  const tauriCore = window.__TAURI__ && window.__TAURI__.core;
  const tauriEvent = window.__TAURI__ && window.__TAURI__.event;

  const invoke = (cmd, args = {}) =>
    tauriCore ? tauriCore.invoke(cmd, args) : Promise.resolve(null);
  const listen = (evt, cb) =>
    tauriEvent ? tauriEvent.listen(evt, (e) => cb(e.payload)) : Promise.resolve(() => {});

  // DOM Elements
  const root = document.getElementById('widget-root');
  const glassShell = document.getElementById('glass-shell');
  const albumBgImg = document.getElementById('album-bg-img');
  const unlockBadge = document.getElementById('unlock-badge');

  // Pill Mode DOM
  const pillArtBtn = document.getElementById('pill-art-btn');
  const pillArtImg = document.getElementById('pill-art-img');
  const pillArtFallback = document.getElementById('pill-art-fallback');
  const pillEq = document.getElementById('pill-eq');
  const pillPlayBtn = document.getElementById('pill-play-btn');
  const pillPlayIcon = document.getElementById('pill-play-icon');
  const pillCurrentLine = document.getElementById('pill-current-line');
  const pillSubLine = document.getElementById('pill-sub-line');
  const pillDemoBtn = document.getElementById('pill-demo-btn');
  const pillModeBtn = document.getElementById('pill-mode-btn');
  const pillLockBtn = document.getElementById('pill-lock-btn');
  const pillProgressFill = document.getElementById('pill-progress-fill');

  // Card / Expanded Header DOM
  const cardArtBtn = document.getElementById('card-art-btn');
  const cardArtImg = document.getElementById('card-art-img');
  const cardArtFallback = document.getElementById('card-art-fallback');
  const trackTitleEl = document.getElementById('track-title');
  const trackArtistEl = document.getElementById('track-artist');
  const liveEq = document.getElementById('live-eq');
  const offsetPill = document.getElementById('offset-pill');

  const prevBtn = document.getElementById('prev-btn');
  const playpauseBtn = document.getElementById('playpause-btn');
  const headerPlayIcon = document.getElementById('header-play-icon');
  const nextBtn = document.getElementById('next-btn');
  const modeBtn = document.getElementById('mode-btn');
  const settingsBtn = document.getElementById('settings-btn');
  const pinBtn = document.getElementById('pin-btn');
  const lockBtn = document.getElementById('lock-btn');
  const closeBtn = document.getElementById('close-btn');

  // Settings Popover DOM
  const settingsPopover = document.getElementById('settings-popover');
  const segBtns = Array.from(document.querySelectorAll('.seg-btn'));
  const offsetMinus = document.getElementById('offset-minus');
  const offsetReset = document.getElementById('offset-reset');
  const offsetPlus = document.getElementById('offset-plus');
  const opacitySlider = document.getElementById('opacity-slider');
  const scaleSlider = document.getElementById('scale-slider');
  const auraSlider = document.getElementById('aura-slider');
  const refreshLyricsBtn = document.getElementById('refresh-lyrics-btn');
  const resetSizeBtn = document.getElementById('reset-size-btn');
  const demoToggleBtn = document.getElementById('demo-toggle-btn');
  const quitBtn = document.getElementById('quit-btn');
  const resizeHandles = Array.from(document.querySelectorAll('.resize-handle'));

  // Stage DOM
  const stateOverlay = document.getElementById('state-overlay');
  const stateMessage = document.getElementById('state-message');
  const idleDemoBtn = document.getElementById('idle-demo-btn');
  const idleRetryBtn = document.getElementById('idle-retry-btn');

  const compactStage = document.getElementById('compact-stage');
  const compactPrev = document.getElementById('compact-prev');
  const compactActive = document.getElementById('compact-active');
  const compactNext = document.getElementById('compact-next');

  const expandedStage = document.getElementById('expanded-stage');
  const expandedList = document.getElementById('expanded-list');
  const resumeSyncBtn = document.getElementById('resume-sync-btn');

  const progressScrubber = document.getElementById('progress-scrubber');
  const scrubberFill = document.getElementById('scrubber-fill');
  const timeCur = document.getElementById('time-cur');
  const timeDur = document.getElementById('time-dur');
  const lyricsBadge = document.getElementById('lyrics-badge');
  const paletteCanvas = document.getElementById('palette-canvas');

  // Live Client State
  let config = {
    mode: 'compact',
    alwaysOnTop: true,
    locked: false,
    glassOpacity: 0.42,
    fontScale: 1.0,
    showTranslation: true,
    auraIntensity: 0.78,
    albumBg: false,
  };

  let media = {
    active: false,
    isDemo: false,
    isPlaying: false,
    title: '',
    artist: '',
    thumbnail: null,
    durationMs: 0,
    anchorPosMs: 0,
    anchorPerfMs: performance.now(),
  };

  let lyrics = {
    status: 'idle',
    synced: false,
    lines: [],
    offsetMs: 0,
    trackDurationMs: 0,
  };

  let activeIndex = -1;
  let lastArtSrc = '';
  let lastHdArtKey = '';
  let hdArtUrl = '';
  let userScrollUntil = 0;
  let expandedNodes = [];

  const PLAY_SVG = '<polygon points="6 4 20 12 6 20 6 4"></polygon>';
  const PAUSE_SVG =
    '<rect x="6" y="4" width="4" height="16" rx="1"></rect><rect x="14" y="4" width="4" height="16" rx="1"></rect>';

  function formatTime(ms) {
    const totalSec = Math.max(0, Math.floor((ms || 0) / 1000));
    const m = Math.floor(totalSec / 60);
    const s = totalSec % 60;
    return `${m}:${s < 10 ? '0' : ''}${s}`;
  }

  function escapeHtml(str = '') {
    return str
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }

  function getLivePositionMs() {
    if (!media.active) return 0;
    let pos = media.anchorPosMs;
    if (media.isPlaying) {
      pos += Math.max(0, performance.now() - media.anchorPerfMs);
    }
    const dur = media.durationMs || lyrics.trackDurationMs || 0;
    if (dur > 0 && pos > dur) {
      pos = media.isDemo ? pos % dur : dur;
    }
    return Math.max(0, pos);
  }

  // ================= CONFIG & APPEARANCE =================
  function applyConfig(nextCfg) {
    if (!nextCfg) return;
    config = { ...config, ...nextCfg };

    root.classList.remove('mode-pill', 'mode-compact', 'mode-expanded');
    root.classList.add(`mode-${config.mode}`);
    root.classList.toggle('is-locked', Boolean(config.locked));
    root.classList.toggle('has-album-bg', Boolean(config.albumBg));

    document.documentElement.style.setProperty('--glass-alpha', String(config.glassOpacity));
    document.documentElement.style.setProperty('--font-scale', String(config.fontScale));
    document.documentElement.style.setProperty('--aura-opacity', String(config.auraIntensity));

    opacitySlider.value = String(Math.round(config.glassOpacity * 100));
    scaleSlider.value = String(Math.round(config.fontScale * 100));
    auraSlider.value = String(Math.round(config.auraIntensity * 100));

    pinBtn.classList.toggle('active', Boolean(config.alwaysOnTop));
    lockBtn.classList.toggle('active', Boolean(config.locked));

    segBtns.forEach((b) => {
      b.classList.toggle('active', b.dataset.mode === config.mode);
    });

    if (config.locked) {
      settingsPopover.classList.add('hidden');
      glassShell.classList.remove('popover-open');
    }

    updateStageVisibility();
    if (config.mode === 'expanded' && activeIndex >= 0) {
      scrollExpandedToActive(true);
    }
  }

  // ================= DYNAMIC ALBUM ART COLOR EXTRACTION =================
  function extractAuraColors(imgSrc) {
    if (!imgSrc || imgSrc === lastArtSrc) return;
    lastArtSrc = imgSrc;

    const img = new Image();
    img.crossOrigin = 'anonymous';
    img.onload = () => {
      try {
        const ctx = paletteCanvas.getContext('2d', { willReadFrequently: true });
        ctx.clearRect(0, 0, 24, 24);
        ctx.drawImage(img, 0, 0, 24, 24);
        const data = ctx.getImageData(0, 0, 24, 24).data;

        const buckets = [];
        for (let i = 0; i < data.length; i += 16) {
          const r = data[i];
          const g = data[i + 1];
          const b = data[i + 2];
          const max = Math.max(r, g, b);
          const min = Math.min(r, g, b);
          const sat = max === 0 ? 0 : (max - min) / max;
          const lum = (r + g + b) / 3;
          if (lum > 28 && lum < 235) {
            // Boost saturation slightly so glass aura feels lush and vibrant
            const boost = 1.2;
            const avg = (r + g + b) / 3;
            const br = Math.min(255, Math.max(35, Math.round(avg + (r - avg) * boost)));
            const bg = Math.min(255, Math.max(35, Math.round(avg + (g - avg) * boost)));
            const bb = Math.min(255, Math.max(35, Math.round(avg + (b - avg) * boost)));
            buckets.push({ r: br, g: bg, b: bb, weight: sat + 0.2 });
          }
        }

        if (buckets.length >= 3) {
          buckets.sort((a, b) => b.weight - a.weight);
          const c1 = buckets[0];
          const c2 = buckets[Math.floor(buckets.length * 0.35)];
          const c3 = buckets[Math.floor(buckets.length * 0.7)];
          document.documentElement.style.setProperty('--aura-1', `${c1.r}, ${c1.g}, ${c1.b}`);
          document.documentElement.style.setProperty('--aura-2', `${c2.r}, ${c2.g}, ${c2.b}`);
          document.documentElement.style.setProperty('--aura-3', `${c3.r}, ${c3.g}, ${c3.b}`);
        }
      } catch (_) {}
    };
    img.src = imgSrc;
  }

  function resetDefaultAura() {
    lastArtSrc = '';
    document.documentElement.style.setProperty('--aura-1', '56, 189, 248');
    document.documentElement.style.setProperty('--aura-2', '168, 85, 247');
    document.documentElement.style.setProperty('--aura-3', '52, 211, 153');
  }

  function maybeUpgradeHdCover(artist, title) {
    if (!title || media.isDemo) return;
    const key = `${artist}::${title}`.toLowerCase();
    if (key === lastHdArtKey) return;
    lastHdArtKey = key;
    hdArtUrl = '';

    const q = encodeURIComponent(`${artist || ''} ${title}`.trim());
    fetch(`https://itunes.apple.com/search?term=${q}&entity=song&limit=2`)
      .then((r) => (r.ok ? r.json() : null))
      .then((json) => {
        if (!json || !Array.isArray(json.results) || !json.results[0]) return;
        if (`${media.artist}::${media.title}`.toLowerCase() !== key) return;
        const url = (json.results[0].artworkUrl100 || '').replace('100x100bb', '800x800bb');
        if (url) {
          const preload = new Image();
          preload.onload = () => {
            if (`${media.artist}::${media.title}`.toLowerCase() === key) {
              hdArtUrl = url;
              albumBgImg.src = url;
              albumBgImg.classList.remove('hidden');
            }
          };
          preload.src = url;
        }
      })
      .catch(() => {});
  }

  // ================= MEDIA SNAPSHOT UPDATES =================
  function applyMediaSnapshot(snap) {
    if (!snap) return;

    media = {
      ...snap,
      anchorPosMs: snap.positionMs || 0,
      anchorPerfMs: performance.now(),
    };

    const playSvg = media.isPlaying ? PAUSE_SVG : PLAY_SVG;
    headerPlayIcon.innerHTML = playSvg;
    pillPlayIcon.innerHTML = playSvg;

    liveEq.classList.toggle('paused', !media.isPlaying || !media.active);
    pillEq.classList.toggle('paused', !media.isPlaying || !media.active);

    demoToggleBtn.textContent = media.isDemo ? 'Stop' : 'Demo';
    pillDemoBtn.textContent = media.isDemo ? 'Stop' : 'Demo';
    pillDemoBtn.classList.toggle('hidden', media.active && !media.isDemo);

    if (!media.active) {
      trackTitleEl.textContent = 'Waiting for Spotify';
      trackArtistEl.textContent = 'Play any song on Spotify Desktop';
      cardArtImg.classList.add('hidden');
      cardArtFallback.classList.remove('hidden');
      pillArtImg.classList.add('hidden');
      pillArtFallback.classList.remove('hidden');
      albumBgImg.classList.add('hidden');
      lastHdArtKey = '';
      hdArtUrl = '';
      pillCurrentLine.textContent = 'Waiting for Spotify…';
      pillSubLine.textContent = 'Play any song to sync lyrics automatically';
      resetDefaultAura();
    } else {
      trackTitleEl.textContent = media.title || 'Unknown Track';
      trackArtistEl.textContent = media.artist || 'Spotify';
      const curKey = `${media.artist}::${media.title}`.toLowerCase();

      if (media.thumbnail) {
        if (cardArtImg.getAttribute('src') !== media.thumbnail) {
          cardArtImg.src = media.thumbnail;
          pillArtImg.src = media.thumbnail;
        }
        if (curKey !== lastHdArtKey || !hdArtUrl) {
          if (albumBgImg.getAttribute('src') !== media.thumbnail) {
            albumBgImg.src = media.thumbnail;
          }
          albumBgImg.classList.remove('hidden');
          maybeUpgradeHdCover(media.artist, media.title);
        }
        cardArtImg.classList.remove('hidden');
        cardArtFallback.classList.add('hidden');
        pillArtImg.classList.remove('hidden');
        pillArtFallback.classList.add('hidden');
        extractAuraColors(media.thumbnail);
      } else {
        cardArtImg.classList.add('hidden');
        cardArtFallback.classList.remove('hidden');
        pillArtImg.classList.add('hidden');
        pillArtFallback.classList.remove('hidden');
        if (curKey !== lastHdArtKey) {
          albumBgImg.classList.add('hidden');
          maybeUpgradeHdCover(media.artist, media.title);
        }
      }
    }

    updateStageVisibility();
  }

  // ================= LYRICS PAYLOAD UPDATES =================
  function formatOffsetSec(offsetMs) {
    const s = (offsetMs || 0) / 1000;
    return `${s > 0 ? '+' : ''}${s.toFixed(1)}s`;
  }

  function applyLyricsPayload(payload) {
    if (!payload) return;
    lyrics = payload;
    activeIndex = -2; // Force stage render on next animation tick

    const offStr = formatOffsetSec(lyrics.offsetMs || 0);
    offsetReset.textContent = offStr;
    if (lyrics.offsetMs) {
      offsetPill.textContent = offStr;
      offsetPill.classList.remove('hidden');
    } else {
      offsetPill.classList.add('hidden');
    }

    if (lyrics.status === 'synced') {
      lyricsBadge.textContent = media.isDemo ? 'LIVE DEMO' : 'SYNCED LRC';
    } else if (lyrics.status === 'plain') {
      lyricsBadge.textContent = 'AUTO SCROLL';
    } else if (lyrics.status === 'instrumental') {
      lyricsBadge.textContent = 'INSTRUMENTAL';
    } else {
      lyricsBadge.textContent = 'LOCAL SMTC';
    }

    buildExpandedList();
    updateStageVisibility();
  }

  function updateStageVisibility() {
    const hasLines = Array.isArray(lyrics.lines) && lyrics.lines.length > 0 && media.active;

    if (!hasLines) {
      stateOverlay.classList.remove('hidden');
      compactStage.classList.add('hidden');
      expandedStage.classList.add('hidden');

      if (!media.active) {
        stateMessage.textContent = 'Open Spotify and play any song — lyrics sync automatically.';
        idleDemoBtn.classList.remove('hidden');
        idleRetryBtn.classList.add('hidden');
      } else if (lyrics.status === 'loading') {
        stateMessage.textContent = `Fetching synced lyrics for “${media.title}”…`;
        idleDemoBtn.classList.add('hidden');
        idleRetryBtn.classList.add('hidden');
        pillCurrentLine.textContent = `Searching lyrics…`;
        pillSubLine.textContent = `${media.title} · ${media.artist}`;
      } else if (lyrics.status === 'not-found') {
        stateMessage.textContent = `No lyrics found on LRCLIB for “${media.title}”.`;
        idleDemoBtn.classList.add('hidden');
        idleRetryBtn.classList.remove('hidden');
        pillCurrentLine.textContent = media.title || 'No lyrics found';
        pillSubLine.textContent = media.artist || '';
      }
      return;
    }

    stateOverlay.classList.add('hidden');
    if (config.mode === 'expanded') {
      compactStage.classList.add('hidden');
      expandedStage.classList.remove('hidden');
    } else {
      compactStage.classList.remove('hidden');
      expandedStage.classList.add('hidden');
    }
  }

  function buildExpandedList() {
    expandedList.innerHTML = '';
    expandedNodes = [];
    if (!Array.isArray(lyrics.lines) || lyrics.lines.length === 0) return;

    const frag = document.createDocumentFragment();
    lyrics.lines.forEach((line, idx) => {
      const row = document.createElement('div');
      row.className = 'exp-line dist-far';
      row.dataset.index = String(idx);

      const mainDiv = document.createElement('div');
      mainDiv.className = 'exp-line-text';
      mainDiv.textContent = line.text;
      row.appendChild(mainDiv);

      if (line.subText && config.showTranslation) {
        const subDiv = document.createElement('div');
        subDiv.className = 'exp-line-sub';
        subDiv.textContent = line.subText;
        row.appendChild(subDiv);
      }

      row.addEventListener('click', (e) => {
        e.stopPropagation();
        seekToLine(idx);
      });

      frag.appendChild(row);
      expandedNodes.push(row);
    });

    expandedList.appendChild(frag);
  }

  function seekToLine(idx) {
    const line = lyrics.lines && lyrics.lines[idx];
    if (!line) return;
    const targetMs = Math.max(0, line.timeMs + (lyrics.offsetMs || 0));
    userScrollUntil = 0;
    resumeSyncBtn.classList.add('hidden');
    invoke('media_command', { cmd: `seek:${targetMs}` });
  }

  // ================= ACTIVE LYRIC RENDERING & SPRING TRANSITIONS =================
  function renderCompactActiveContent(line) {
    if (!line) {
      compactActive.innerHTML = '';
      return;
    }

    if (line.isInterlude) {
      compactActive.innerHTML = `
        <div class="interlude-dots" id="active-interlude">
          <span class="interlude-dot"></span>
          <span class="interlude-dot"></span>
          <span class="interlude-dot"></span>
        </div>
      `;
      return;
    }

    if (Array.isArray(line.words) && line.words.length > 0) {
      const wordsHtml = line.words
        .map(
          (w, wi) =>
            `<span class="karaoke-word" data-widx="${wi}" data-wms="${w.timeMs}">${escapeHtml(
              w.text
            )}</span>`
        )
        .join('');
      const subHtml =
        line.subText && config.showTranslation
          ? `<div class="active-lyric-sub">${escapeHtml(line.subText)}</div>`
          : '';
      compactActive.innerHTML = `<div class="active-lyric-words">${wordsHtml}</div>${subHtml}`;
      return;
    }

    const subHtml =
      line.subText && config.showTranslation
        ? `<div class="active-lyric-sub">${escapeHtml(line.subText)}</div>`
        : '';
    compactActive.innerHTML = `<div class="active-lyric-main">${escapeHtml(line.text)}</div>${subHtml}`;
  }

  function onActiveLineChanged(newIdx, steppedForward) {
    const lines = lyrics.lines || [];
    const prevLine = newIdx > 0 ? lines[newIdx - 1] : null;
    const curLine = newIdx >= 0 ? lines[newIdx] : lines[0];
    const nextLine = newIdx + 1 < lines.length ? lines[newIdx + 1] : null;

    // 1. Update Compact 3-Line Stage
    compactPrev.textContent = prevLine ? prevLine.text : '';
    compactPrev.onclick = prevLine ? () => seekToLine(newIdx - 1) : null;

    renderCompactActiveContent(curLine);

    compactNext.textContent = nextLine ? nextLine.text : '';
    compactNext.onclick = nextLine ? () => seekToLine(newIdx + 1) : null;

    if (steppedForward) {
      compactStage.classList.remove('step-up');
      // Trigger reflow so spring animation replays cleanly on consecutive lines
      void compactStage.offsetWidth;
      compactStage.classList.add('step-up');
    }

    // 2. Update Mini Pill Stage
    if (curLine) {
      pillCurrentLine.style.animation = 'none';
      void pillCurrentLine.offsetWidth;
      pillCurrentLine.style.animation = '';
      pillCurrentLine.textContent = curLine.text;
      pillSubLine.textContent =
        curLine.subText ||
        (nextLine ? `Next: ${nextLine.text}` : `${media.title} · ${media.artist}`);
    }

    // 3. Update Expanded Stage Classes & Spring Center Scroll
    expandedNodes.forEach((node, idx) => {
      const dist = Math.abs(idx - newIdx);
      node.classList.toggle('is-active', idx === newIdx);
      node.classList.toggle('dist-1', dist === 1);
      node.classList.toggle('dist-2', dist === 2);
      node.classList.toggle('dist-far', dist >= 3);
    });

    if (config.mode === 'expanded' && performance.now() > userScrollUntil) {
      scrollExpandedToActive(false);
    }
  }

  function scrollExpandedToActive(instant = false) {
    if (activeIndex < 0 || !expandedNodes[activeIndex]) return;
    const targetEl = expandedNodes[activeIndex];
    const listRect = expandedList.getBoundingClientRect();
    const targetTop =
      targetEl.offsetTop - listRect.height * 0.38 + targetEl.offsetHeight * 0.5;
    expandedList.scrollTo({
      top: Math.max(0, targetTop),
      behavior: instant ? 'auto' : 'smooth',
    });
  }

  // ================= 60/120FPS ANIMATION LOOP =================
  function animationLoop() {
    if (media.active) {
      const rawPosMs = getLivePositionMs();
      const durMs = media.durationMs || lyrics.trackDurationMs || 0;

      // Update Scrubber & Pill Progress
      if (durMs > 0) {
        const pct = Math.max(0, Math.min(100, (rawPosMs / durMs) * 100));
        scrubberFill.style.width = `${pct.toFixed(2)}%`;
        pillProgressFill.style.width = `${pct.toFixed(2)}%`;
        timeCur.textContent = formatTime(rawPosMs);
        timeDur.textContent = formatTime(durMs);
      } else {
        scrubberFill.style.width = '0%';
        pillProgressFill.style.width = '0%';
        timeCur.textContent = formatTime(rawPosMs);
        timeDur.textContent = '--:--';
      }

      // Sync Active Lyric Line & Intra-Line Karaoke Sweep
      const lines = lyrics.lines;
      if (Array.isArray(lines) && lines.length > 0) {
        // Effective lyric clock: subtract offsetMs (positive offset = delay lyrics later)
        const lyricClockMs = rawPosMs - (lyrics.offsetMs || 0);

        // Binary search for current active line
        let lo = 0;
        let hi = lines.length - 1;
        let idx = -1;
        while (lo <= hi) {
          const mid = (lo + hi) >>> 1;
          if (lines[mid].timeMs <= lyricClockMs) {
            idx = mid;
            lo = mid + 1;
          } else {
            hi = mid - 1;
          }
        }
        if (idx === -1) idx = 0;

        if (idx !== activeIndex) {
          const steppedForward = idx === activeIndex + 1;
          activeIndex = idx;
          onActiveLineChanged(idx, steppedForward);
        }

        const activeLine = lines[idx];
        if (activeLine) {
          const span = Math.max(350, (activeLine.endMs || activeLine.timeMs + 3500) - activeLine.timeMs);
          const lineFrac = Math.max(0, Math.min(1, (lyricClockMs - activeLine.timeMs) / span));
          document.documentElement.style.setProperty(
            '--line-progress',
            `${(lineFrac * 100).toFixed(1)}%`
          );

          if (activeLine.isInterlude) {
            const dots = compactActive.querySelectorAll('.interlude-dot');
            if (dots.length === 3) {
              dots[0].classList.toggle('lit', lineFrac >= 0.12);
              dots[1].classList.toggle('lit', lineFrac >= 0.45);
              dots[2].classList.toggle('lit', lineFrac >= 0.78);
            }
          } else if (Array.isArray(activeLine.words) && activeLine.words.length > 0) {
            const wordSpans = compactActive.querySelectorAll('.karaoke-word');
            wordSpans.forEach((sp) => {
              const wms = Number(sp.dataset.wms || 0);
              sp.classList.toggle('sung', lyricClockMs >= wms);
            });
          }
        }
      }
    }

    requestAnimationFrame(animationLoop);
  }

  // ================= INTERACTIVE EVENTS & DRAGGING =================
  glassShell.addEventListener('mousemove', (e) => {
    const rect = glassShell.getBoundingClientRect();
    const xPct = ((e.clientX - rect.left) / Math.max(1, rect.width)) * 100;
    const yPct = ((e.clientY - rect.top) / Math.max(1, rect.height)) * 100;
    document.documentElement.style.setProperty('--mx', `${xPct.toFixed(1)}%`);
    document.documentElement.style.setProperty('--my', `${yPct.toFixed(1)}%`);
  });

  // Smooth Native Rust DPI-Safe Window Dragging
  glassShell.addEventListener('mousedown', (e) => {
    if (e.button !== 0 || config.locked) return;
    if (e.target.closest('.no-drag, button, input, .resize-handle')) return;

    invoke('start_drag');
    const stop = () => {
      invoke('end_drag');
      window.removeEventListener('mouseup', stop);
      window.removeEventListener('blur', stop);
    };
    window.addEventListener('mouseup', stop);
    window.addEventListener('blur', stop);
  });

  // Smooth 8-Direction Edge & Corner Resizing
  resizeHandles.forEach((handle) => {
    handle.addEventListener('mousedown', (e) => {
      if (e.button !== 0 || config.locked) return;
      e.preventDefault();
      e.stopPropagation();

      const dir = handle.dataset.resize;
      if (!dir) return;

      invoke('start_resize', { dir });
      const stopResize = () => {
        invoke('end_resize');
        window.removeEventListener('mouseup', stopResize);
        window.removeEventListener('blur', stopResize);
      };
      window.addEventListener('mouseup', stopResize);
      window.addEventListener('blur', stopResize);
    });

    if (handle.classList.contains('rz-se')) {
      handle.addEventListener('dblclick', (e) => {
        e.stopPropagation();
        invoke('reset_size').then(applyConfig);
      });
    }
  });

  if (resetSizeBtn) {
    resetSizeBtn.addEventListener('click', () => {
      invoke('reset_size').then(applyConfig);
    });
  }

  // Keep Expanded mode active lyric centered dynamically while resizing
  if (typeof ResizeObserver !== 'undefined') {
    const ro = new ResizeObserver(() => {
      if (config.mode === 'expanded' && activeIndex >= 0 && performance.now() > userScrollUntil) {
        scrollExpandedToActive(true);
      }
    });
    ro.observe(expandedStage);
  }

  // Transport & Album Background Toggle Controls
  const togglePlay = (e) => {
    e.stopPropagation();
    invoke('media_command', { cmd: 'playpause' });
  };
  playpauseBtn.addEventListener('click', togglePlay);
  if (pillPlayBtn) pillPlayBtn.addEventListener('click', togglePlay);

  const toggleAlbumBackground = (e) => {
    e.stopPropagation();
    const nextVal = !config.albumBg;
    config.albumBg = nextVal;
    root.classList.toggle('has-album-bg', nextVal);
    invoke('update_settings', { patch: { albumBg: nextVal } }).then(applyConfig);
  };
  cardArtBtn.addEventListener('click', toggleAlbumBackground);
  pillArtBtn.addEventListener('click', toggleAlbumBackground);

  prevBtn.addEventListener('click', () => invoke('media_command', { cmd: 'prev' }));
  nextBtn.addEventListener('click', () => invoke('media_command', { cmd: 'next' }));

  const cycleMode = () => invoke('cycle_mode').then(applyConfig);
  modeBtn.addEventListener('click', cycleMode);
  pillModeBtn.addEventListener('click', cycleMode);

  segBtns.forEach((btn) => {
    btn.addEventListener('click', () => {
      invoke('set_mode', { mode: btn.dataset.mode }).then(applyConfig);
    });
  });

  pinBtn.addEventListener('click', () => {
    invoke('toggle_always_on_top').then(applyConfig);
  });

  const toggleLock = () => invoke('toggle_lock').then(applyConfig);
  lockBtn.addEventListener('click', toggleLock);
  pillLockBtn.addEventListener('click', toggleLock);
  unlockBadge.addEventListener('click', toggleLock);

  closeBtn.addEventListener('click', () => invoke('hide_to_tray'));
  closeBtn.addEventListener('contextmenu', (e) => {
    e.preventDefault();
    invoke('quit_app');
  });
  quitBtn.addEventListener('click', () => invoke('quit_app'));

  // Settings Popover
  settingsBtn.addEventListener('click', (e) => {
    e.stopPropagation();
    const isHidden = settingsPopover.classList.toggle('hidden');
    glassShell.classList.toggle('popover-open', !isHidden);
  });

  document.addEventListener('mousedown', (e) => {
    if (
      !settingsPopover.classList.contains('hidden') &&
      !settingsPopover.contains(e.target) &&
      !settingsBtn.contains(e.target)
    ) {
      settingsPopover.classList.add('hidden');
      glassShell.classList.remove('popover-open');
    }
  });

  opacitySlider.addEventListener('input', () => {
    const val = Number(opacitySlider.value) / 100;
    document.documentElement.style.setProperty('--glass-alpha', String(val));
    invoke('update_settings', { patch: { glassOpacity: val } });
  });

  scaleSlider.addEventListener('input', () => {
    const val = Number(scaleSlider.value) / 100;
    document.documentElement.style.setProperty('--font-scale', String(val));
    invoke('update_settings', { patch: { fontScale: val } });
  });

  auraSlider.addEventListener('input', () => {
    const val = Number(auraSlider.value) / 100;
    document.documentElement.style.setProperty('--aura-opacity', String(val));
    invoke('update_settings', { patch: { auraIntensity: val } });
  });

  offsetMinus.addEventListener('click', () => invoke('adjust_offset', { deltaMs: -200 }));
  offsetPlus.addEventListener('click', () => invoke('adjust_offset', { deltaMs: 200 }));
  offsetReset.addEventListener('click', () => invoke('reset_offset'));

  refreshLyricsBtn.addEventListener('click', () => invoke('refresh_lyrics'));
  idleRetryBtn.addEventListener('click', () => invoke('refresh_lyrics'));

  const triggerDemo = () => invoke('toggle_demo');
  demoToggleBtn.addEventListener('click', triggerDemo);
  idleDemoBtn.addEventListener('click', triggerDemo);
  pillDemoBtn.addEventListener('click', triggerDemo);

  // Scrubber Click-to-Seek
  progressScrubber.addEventListener('click', (e) => {
    const dur = media.durationMs || lyrics.trackDurationMs || 0;
    if (!media.active || dur <= 0) return;
    const rect = progressScrubber.getBoundingClientRect();
    const x = Math.max(0, Math.min(rect.width, e.clientX - rect.left));
    const targetMs = Math.round((x / Math.max(1, rect.width)) * dur);
    invoke('media_command', { cmd: `seek:${targetMs}` });
  });

  // Pause auto-scroll temporarily when user manually wheels through Expanded lyrics
  expandedList.addEventListener(
    'wheel',
    () => {
      userScrollUntil = performance.now() + 4000;
      resumeSyncBtn.classList.remove('hidden');
    },
    { passive: true }
  );

  resumeSyncBtn.addEventListener('click', () => {
    userScrollUntil = 0;
    resumeSyncBtn.classList.add('hidden');
    scrollExpandedToActive(false);
  });

  // ================= BOOTSTRAP & TAURI EVENT LISTENERS =================
  listen('media:state', applyMediaSnapshot);
  listen('lyrics:update', applyLyricsPayload);
  listen('window:config', applyConfig);
  listen('lock:badge-hover', (isHovering) => {
    unlockBadge.classList.toggle('badge-hot', Boolean(isHovering));
  });

  invoke('get_initial_state').then((init) => {
    if (init) {
      applyConfig(init.config);
      applyMediaSnapshot(init.media);
      applyLyricsPayload(init.lyrics);
    }
  });

  requestAnimationFrame(animationLoop);
})();
