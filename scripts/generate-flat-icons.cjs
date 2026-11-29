#!/usr/bin/env node
// Generate zarg icon themes. Requires the repository's Playwright package.
const fs = require('node:fs/promises');
const path = require('node:path');
const { chromium } = require('playwright');

const root = path.resolve(__dirname, '..');
const crystal = process.argv.includes('--crystal');
const source = path.join(root, `zarlib-gui/assets/${crystal ? 'flat' : 'crystal'}`);
const output = path.join(root, `zarlib-gui/assets/${crystal ? 'crystal' : 'flat'}`);
const ink = '#27364f';
const blue = '#2563eb';
const cyan = '#0891b2';
const green = '#16a36a';
const amber = '#e99a24';
const red = '#e5484d';
const purple = '#7c57cb';
const pale = '#e9eff8';
const white = '#ffffff';

const stroke = (content, color = ink, width = 1.8) =>
  `<g fill="none" stroke="${color}" stroke-width="${width}" stroke-linecap="round" stroke-linejoin="round">${content}</g>`;
const text = (value, x = 12, y = 16, size = 8, color = white) =>
  `<text x="${x}" y="${y}" fill="${color}" font-family="DejaVu Sans,sans-serif" font-weight="700" font-size="${size}" text-anchor="middle">${value}</text>`;
const badge = (symbol, color = blue) =>
  `<circle cx="18" cy="18" r="5.5" fill="${white}"/><circle cx="18" cy="18" r="4.6" fill="${color}"/>${symbol}`;
const plus = stroke('<path d="M18 15.8v4.4m-2.2-2.2h4.4"/>', white, 1.5);
const minus = stroke('<path d="M15.8 18h4.4"/>', white, 1.5);
const check = stroke('<path d="m15.7 18 1.5 1.5 3.1-3.1"/>', white, 1.5);
const down = stroke('<path d="M18 15.5v4.4m-1.8-1.8 1.8 1.8 1.8-1.8"/>', white, 1.5);
const cross = stroke('<path d="m16.4 16.4 3.2 3.2m0-3.2-3.2 3.2"/>', white, 1.5);
const doc = `<path d="M5 2h9l5 5v15H5z" fill="${pale}"/><path d="M14 2v5h5" fill="#c6d6ef"/>`;
const folder = `<path d="M2 5h8l2 2h10v12a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2z" fill="${amber}"/><path d="M2 9h20v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2z" fill="#f3b84e"/>`;
const box = `<rect x="3" y="6" width="18" height="15" rx="2" fill="#e9a23c"/><path d="M3 9h18V6H3z" fill="#c98126"/><path d="M10 6h4v6h-4z" fill="${pale}"/>`;
const lock = `<rect x="7" y="10" width="10" height="10" rx="2" fill="${blue}"/>${stroke('<path d="M9 10V7a3 3 0 1 1 6 0v3M12 14v2"/>', white, 1.5)}`;
const documentLock = (open, color) => {
  const shackle = open
    ? 'M13 15v-4a3.5 3.5 0 0 1 7-.8'
    : 'M13 15v-3a3.5 3.5 0 0 1 7 0v3';
  return `${doc}${strokes(shackle, white, 3.6)}${strokes(shackle, ink, 2)}
    <rect x="10.5" y="14" width="12" height="8" rx="1.5" fill="${color}" stroke="${white}" stroke-width="1"/>
    ${strokes('M16.5 17v2', white, 1.5)}`;
};
const shield = (color) => `<path d="M12 2 20 5v6c0 5-3 8-8 11-5-3-8-6-8-11V5z" fill="${color}"/>`;
const circle = (color, content) => `<circle cx="12" cy="12" r="9" fill="${color}"/>${content}`;
const documentLabel = (label, color = blue) =>
  `${doc}<rect x="3" y="13" width="18" height="7" rx="2" fill="${color}"/>${text(label, 12, 18.1, label.length > 3 ? 5 : 6)}`;
const strokes = (paths, color = ink, width = 1.8) => stroke(`<path d="${paths}"/>`, color, width);
const mix = (color, target, amount) => {
  const channels = color.match(/[0-9a-f]{2}/gi).map((part) => parseInt(part, 16));
  return `#${channels.map((channel) =>
    Math.round(channel + (target - channel) * amount).toString(16).padStart(2, '0')).join('')}`;
};
function crystalArtwork(artwork) {
  const highContrast = artwork
    .replace(/#64809f/gi, '#334155')
    .replace(/#c6d6ef/gi, '#a7bddb');
  const gradients = new Map();
  const shaded = highContrast.replace(/fill="(#[0-9a-f]{6})"/gi, (fill, color) => {
    if (['#ffffff', '#ff142a', '#000000'].includes(color.toLowerCase())) return fill;
    if (!gradients.has(color)) gradients.set(color, `color${gradients.size}`);
    return `fill="url(#${gradients.get(color)})"`;
  });
  const fills = [...gradients].map(([color, id]) =>
    `<linearGradient id="${id}" x2="0" y2="1"><stop stop-color="${mix(color, 255, .4)}"/><stop offset=".5" stop-color="${color}"/><stop offset="1" stop-color="${mix(color, 0, .28)}"/></linearGradient>`).join('');
  const preserveContrast = artwork.includes('#000000');
  const gloss = artwork.includes('#ff142a') || preserveContrast
    ? ''
    : '<rect width="24" height="24" fill="url(#gloss)" mask="url(#shape)"/>';
  const bevelled = artwork.includes('#ff142a') || preserveContrast
    ? shaded
    : `<g filter="url(#bevel)">${shaded}</g>`;
  return `<defs>${fills}
    <linearGradient id="gloss" x2="0" y2="1">
      <stop stop-color="#fff" stop-opacity=".35"/>
      <stop offset=".45" stop-color="#fff" stop-opacity=".08"/>
      <stop offset=".5" stop-color="#fff" stop-opacity=".02"/>
      <stop offset="1" stop-color="#102543" stop-opacity=".22"/>
    </linearGradient>
    <filter id="bevel" x="-20%" y="-20%" width="140%" height="140%" color-interpolation-filters="sRGB">
      <feGaussianBlur in="SourceAlpha" stdDeviation=".45" result="blur"/>
      <feSpecularLighting in="blur" surfaceScale="2" specularConstant=".65" specularExponent="18" lighting-color="#fff" result="light">
        <feDistantLight azimuth="225" elevation="55"/>
      </feSpecularLighting>
      <feComposite in="light" in2="SourceAlpha" operator="in" result="shine"/>
      <feBlend in="SourceGraphic" in2="shine" mode="screen"/>
    </filter>
    <mask id="shape" style="mask-type:alpha">${highContrast}</mask>
  </defs><g stroke="#142033" stroke-width=".9" stroke-opacity=".75" stroke-linejoin="round" paint-order="stroke fill">${bevelled}</g>
  ${gloss}`;
}
const glyphs = {
  'application-exit': `${strokes('M10 4H5v16h5 M13 8l4 4-4 4 M8 12h9')}`,
  'archive-extract': box + badge(down, blue),
  'archive-insert-directory': folder + badge(plus, green),
  'archive-insert': box + badge(plus, green),
  'archive-remove': box + badge(minus, red),
  'archive-test': box + badge(check, green),
  'commit-diff': `<circle cx="6.5" cy="8" r="5" fill="${green}" stroke="${white}" stroke-width="1"/><path d="M6.5 5.4v5.2m-2.6-2.6h5.2" fill="none" stroke="${white}" stroke-width="1.2" stroke-linecap="round"/><circle cx="17.5" cy="8" r="5" fill="${red}" stroke="${white}" stroke-width="1"/><path d="M15 8h5" fill="none" stroke="${white}" stroke-width="1.2" stroke-linecap="round"/><circle cx="12" cy="18" r="5" fill="${amber}" stroke="${white}" stroke-width="1"/><path d="m12 14.7.9 2.1 2.3.2-1.8 1.5.6 2.2-2-1.2-2 1.2.6-2.2-1.8-1.5 2.3-.2z" fill="${white}"/>`,
  benchmark: `<path d="M4 19a8 8 0 1 1 16 0" fill="${pale}"/>${strokes('M4 19a8 8 0 1 1 16 0M12 17l4-5M8 16h0M12 11h0M17 16h0', blue, 2)}`,
  'change-commits': `${strokes('M7 4v16M7 8h7l3-3M7 16h7l3 3', blue)}<g fill="${cyan}"><circle cx="7" cy="4" r="2"/><circle cx="7" cy="20" r="2"/><circle cx="17" cy="5" r="2"/><circle cx="17" cy="19" r="2"/></g>`,
  configure: `${circle(pale, '')}${strokes('M5 7h14M5 12h14M5 17h14', ink, 2)}<g fill="${blue}"><circle cx="9" cy="7" r="2"/><circle cx="15" cy="12" r="2"/><circle cx="10" cy="17" r="2"/></g>`,
  'dialog-cancel': circle(red, strokes('M8 8l8 8M16 8l-8 8', white, 2)),
  'dialog-close': circle(ink, strokes('M8 8l8 8M16 8l-8 8', white, 2)),
  'dialog-information': circle(blue, text('i', 12, 17.5, 15)),
  'dialog-ok-apply': circle(green, strokes('m7 12 3 3 7-7', white, 2)),
  'dialog-ok': circle(blue, strokes('m7 12 3 3 7-7', white, 2)),
  'dialog-password': lock,
  'dialog-warning': `<path d="M12 2 23 21H1z" fill="${amber}"/>${strokes('M12 8v6M12 17h0', white, 2)}`,
  'document-decrypt': documentLock(true, green),
  'document-encrypt': documentLock(false, blue),
  'document-new': doc + badge(plus, green),
  'document-open-folder': folder + badge(stroke('<path d="M15.5 18h5m-2-2 2 2-2 2"/>', white, 1.4)),
  'document-open': folder + `<path d="m3 11 3-3h16l-3 11H2z" fill="#f7c765"/>`,
  'document-preview-archive': box + badge(stroke('<circle cx="17.5" cy="17.5" r="1.7"/><path d="m19 19 1.3 1.3"/>', white, 1.2)),
  'document-properties': doc + badge(stroke('<path d="M18 17.4v2.3M18 15.7h0"/>', white, 1.5)),
  'document-save': `<path d="M4 3h14l3 3v15H3V3z" fill="${blue}"/><path d="M7 3h9v6H7zM7 14h10v7H7z" fill="${pale}"/><path d="M13 4h2v4h-2z" fill="${ink}"/>`,
  'edit-clear': `<path d="m5 15 8-9 6 5-8 9H8z" fill="${purple}"/>${strokes('m5 15 6 5h9', ink)}`,
  edit: `<path d="M11.2 5H7.4A3.4 3.4 0 0 0 4 8.4v8.2A3.4 3.4 0 0 0 7.4 20h8.2a3.4 3.4 0 0 0 3.4-3.4v-3.4" fill="none" stroke="#000000" stroke-width="1.8" stroke-linecap="round"/><path d="m8.3 16.7.5-3.1L16.2 6l2.8 2.8-7.4 7.4z" fill="#d9dce3" stroke="#000000" stroke-width="1.1" stroke-linejoin="round"/><path d="m14.8 7.4 2.8 2.8 2.1-2.1a2 2 0 0 0 0-2.8l-1.9-1.9a2 2 0 0 0-2.8 0l-2.1 2.1z" fill="${blue}" stroke="#000000" stroke-width="1.1" stroke-linejoin="round"/>`,
  'edit-find': `<path d="M4.6 9 6 4.5h3L10.4 9m3.2 0L15 4.5h3L19.4 9" fill="#64748b"/><path d="M3.3 10h6.9l1.1 6H2.2zm10.5 0h6.9l1.1 6h-9.1z" fill="${ink}"/><path d="M10 10h4v3h-4z" fill="#64748b"/><circle cx="6.7" cy="16.5" r="4.2" fill="${ink}"/><circle cx="17.3" cy="16.5" r="4.2" fill="${ink}"/><circle cx="6.7" cy="16.5" r="2.7" fill="${blue}"/><circle cx="17.3" cy="16.5" r="2.7" fill="${blue}"/><circle cx="5.8" cy="15.6" r=".7" fill="${white}"/><circle cx="16.4" cy="15.6" r=".7" fill="${white}"/>`,
  'edit-select-all': `<rect x="7.4" y="2" width="14.2" height="16.2" rx="2.4" fill="${white}" stroke="#000000" stroke-width="2.7"/><rect x="2" y="6" width="14.5" height="16" rx="2.4" fill="${white}" stroke="#000000" stroke-width="2.7"/>${strokes('m5.5 13.5 3 3.3 6.7-8.4', '#ff142a', 2.7)}`,
  'edit-select-invert': `<g fill="${white}" stroke="#000000" stroke-width="1.6"><rect x="1" y="1" width="5.3" height="5.3" rx="1.2"/><rect x="17.7" y="1" width="5.3" height="5.3" rx="1.2"/><rect x="1" y="9.35" width="5.3" height="5.3" rx="1.2"/><rect x="17.7" y="9.35" width="5.3" height="5.3" rx="1.2"/><rect x="1" y="17.7" width="5.3" height="5.3" rx="1.2"/><rect x="17.7" y="17.7" width="5.3" height="5.3" rx="1.2"/></g>${strokes('m2.2 3.6 1.1 1.1 2-2.4 M18.7 11.9l1.1 1.1 2-2.4 M3.2 19.9l1.1 1.1 2-2.4', '#000000', 0.85)}${strokes('M8.2 12h7.2m-2.5-2.4 2.5 2.4-2.5 2.4', '#000000', 1.6)}`,
  error: circle(red, strokes('M12 6v7M12 17h0', white, 2.2)),
  'folder-new': folder + badge(plus, green),
  'go-up': circle(blue, strokes('M12 18V6m-5 5 5-5 5 5', white, 2)),
  'help-about': circle(blue, `${text('i', 12, 17.5, 15)}`),
  'join-commits': `${strokes('M6 5v3a6 6 0 0 0 6 6v4M18 5v3a6 6 0 0 1-6 6', blue, 2)}<g fill="${cyan}"><circle cx="6" cy="5" r="2"/><circle cx="18" cy="5" r="2"/><circle cx="12" cy="19" r="2"/></g>`,
  'list-add': `${strokes('M4 6h11M4 11h11M4 16h7', ink, 2)}${badge(plus, green)}`,
  'list-remove': `${strokes('M4 6h11M4 11h11M4 16h7', ink, 2)}${badge(minus, red)}`,
  'online-help': circle(cyan, `${strokes('M3 12h18M12 3c-4 4-4 14 0 18M12 3c4 4 4 14 0 18', white, 1.2)}${badge(text('?', 18, 20.5, 7), blue)}`),
  publish: `${strokes('M12 16V4m-4 4 4-4 4 4M4 16v4h16v-4', blue, 2)}`,
  question: circle(blue, text('?', 12, 17.5, 15)),
  tools: `${strokes('M5 4a5 5 0 0 0 6 6l8 8-2 2-8-8a5 5 0 0 1-6-6l3 2 2-2z', ink, 2)}`,
  'trash-empty': `<path d="M6 7h12l-1 14H7z" fill="${blue}"/>${strokes('M4 6h16M9 4h6M10 10v7M14 10v7', ink, 1.6)}`,
  undo: `${strokes('M8 7 4 11l4 4M5 11h8a6 6 0 0 1 6 6v2', blue, 2.3)}`,
  'view-filter': `<path d="M3 4h18l-7 8v6l-4 2v-8z" fill="${blue}"/>`,
  'view-refresh': `${strokes('M20 10a8 8 0 0 0-14-3L4 9m0-4v4h4M4 14a8 8 0 0 0 14 3l2-2m0 4v-4h-4', blue, 2)}`,
  'view-compact': `<g fill="${blue}">${[3, 8, 13, 18].map((y) => [2, 9, 16].map((x) => `<rect x="${x}" y="${y}" width="4.5" height="3.2" rx=".45"/>`).join('')).join('')}</g>`,
  'view-details': `<g fill="${blue}"><rect x="2" y="3" width="4" height="3.2" rx=".4"/><rect x="8" y="3" width="13" height="2.2" rx=".5"/><rect x="8" y="5.3" width="9" height="1.4" rx=".4"/><rect x="2" y="8" width="4" height="3.2" rx=".4"/><rect x="8" y="8" width="10" height="2.2" rx=".5"/><rect x="8" y="10.3" width="13" height="1.4" rx=".4"/><rect x="2" y="13" width="4" height="3.2" rx=".4"/><rect x="8" y="13" width="13" height="2.2" rx=".5"/><rect x="8" y="15.3" width="7" height="1.4" rx=".4"/><rect x="2" y="18" width="4" height="3.2" rx=".4"/><rect x="8" y="18" width="11" height="2.2" rx=".5"/><rect x="8" y="20.3" width="9" height="1.4" rx=".4"/></g>`,
  'view-normal': `<g fill="${blue}"><rect x="2" y="2" width="8.5" height="8" rx=".8"/><rect x="13.5" y="2" width="8.5" height="8" rx=".8"/><rect x="2" y="14" width="8.5" height="8" rx=".8"/><rect x="13.5" y="14" width="8.5" height="8" rx=".8"/></g>`,
  'view-structured': `${folder}<path d="M5 10v7m0-4h4m-4 4h4m-4-7h4" fill="none" stroke="${ink}" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/><circle cx="10" cy="10" r="1.1" fill="${blue}"/><circle cx="10" cy="13" r="1.1" fill="${blue}"/><circle cx="10" cy="17" r="1.1" fill="${blue}"/>`,
  view: `${strokes('M2 12s4-6 10-6 10 6 10 6-4 6-10 6S2 12 2 12z', blue, 1.8)}<circle cx="12" cy="12" r="3" fill="${blue}"/>`,
  'drive-harddisk': `<rect x="3" y="4" width="18" height="16" rx="3" fill="#64748b"/><rect x="5" y="6" width="14" height="8" rx="1" fill="${pale}"/><circle cx="17" cy="17" r="1.3" fill="${green}"/>`,
  'application-octet-stream': documentLabel('BIN', '#64748b'),
  'application-pdf': documentLabel('PDF', red),
  'application-vnd.ms-excel': documentLabel('X', green),
  'application-vnd.ms-powerpoint': documentLabel('P', '#dc653c'),
  'application-vnd.ms-word': documentLabel('W', blue),
  'application-x-archive': box,
  'application-x-javascript': documentLabel('JS', '#c18a00'),
  'audio-x-generic': `${doc}${strokes('M12 8v8a2 2 0 1 1-2-2h2M12 8l4-1v6a2 2 0 1 1-2-2h2', purple, 1.8)}`,
  'emblem-symbolic-link': `${strokes('M10 15 8 17a4 4 0 0 1-6-6l4-4a4 4 0 0 1 6 0M14 9l2-2a4 4 0 0 1 6 6l-4 4a4 4 0 0 1-6 0M8 16l8-8', blue, 2)}`,
  'image-x-generic': `${doc}<rect x="7" y="8" width="10" height="10" rx="1" fill="${cyan}"/><circle cx="14" cy="10.5" r="1.3" fill="${white}"/><path d="m7 17 3.2-4 2.4 2.4 1.5-1.5L17 17z" fill="${white}"/>`,
  'text-plain': `${doc}${strokes('M8 10h8M8 13h8M8 16h6M8 19h5', '#64809f', 1.4)}`,
  'text-x-csrc': documentLabel('C', blue),
  'text-x-java': documentLabel('JAVA', red),
  'text-x-python': documentLabel('PY', blue),
  'text-x-script': documentLabel('SH', green),
  unknown: documentLabel('?', '#64748b'),
  'video-x-generic': `${doc}<rect x="7" y="8" width="10" height="9" rx="1.5" fill="${purple}"/><path d="m11 10 4 2.5-4 2.5z" fill="${white}"/>`,
  bookmarks: `<path d="M6 3h12v18l-6-4-6 4z" fill="${blue}"/><path d="m12 6 .8 1.7 1.9.3-1.4 1.3.4 1.9-1.7-.9-1.7.9.3-1.9L9.3 8l1.9-.3z" fill="${white}"/>`,
  folder,
  'dialog-error': circle(red, strokes('M12 6v7M12 17h0', white, 2.2)),
  'security-high': shield(green) + strokes('m8 12 3 3 5-6', white, 2),
  'security-low': shield(red) + strokes('M12 7v6M12 16h0', white, 2),
  'security-medium': shield(amber) + strokes('M12 7v6M12 16h0', white, 2),
};

async function main() {
  const selected = new Set(process.argv.slice(2).filter((arg) => arg !== '--crystal'));
  const browser = await chromium.launch({
    headless: true,
    executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH || undefined,
  });
  try {
    const page = await browser.newPage({ deviceScaleFactor: 1 });
    const categories = ['actions', 'devices', 'mimetypes', 'places', 'status'];
    let count = 0;
    for (const category of categories) {
      const directory = path.join(source, category);
      const destination = path.join(output, category);
      await fs.mkdir(destination, { recursive: true });
      for (const filename of (await fs.readdir(directory)).filter((name) => name.endsWith('.png')).sort()) {
        const name = filename.slice(0, -4);
        if (selected.size > 0 && !selected.has(name)) continue;
        const artwork = glyphs[name];
        if (!artwork) throw new Error(`Missing flat icon design: ${category}/${filename}`);
        const png = await fs.readFile(path.join(directory, filename));
        if (png.toString('hex', 0, 8) !== '89504e470d0a1a0a') throw new Error(`Invalid PNG: ${filename}`);
        const sourceWidth = png.readUInt32BE(16);
        const sourceHeight = png.readUInt32BE(20);
        const resize = sourceWidth < 48 || sourceHeight < 48;
        const width = resize ? 48 : sourceWidth;
        const height = resize ? 48 : sourceHeight;
        const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 24 24">${crystal ? crystalArtwork(artwork) : artwork}</svg>`;
        await page.setViewportSize({ width, height });
        await page.setContent(`<style>html,body{margin:0;width:100%;height:100%;overflow:hidden;background:transparent}</style>${svg}`);
        await page.evaluate(() => document.fonts.ready);
        const result = await page.screenshot({ path: path.join(destination, filename), omitBackground: true });
        if (crystal && category === 'actions' && ['dialog-close', 'dialog-cancel', 'dialog-ok'].includes(name)) {
          await fs.writeFile(path.join(root, 'zarmount/assets/crystal/actions', filename), result);
        }
        count += 1;
      }
    }
    console.log(`Generated ${count} ${crystal ? 'Crystal' : 'Flat'} PNG icons in ${output}`);
  } finally {
    await browser.close();
  }
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
