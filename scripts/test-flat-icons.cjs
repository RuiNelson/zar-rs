const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const { test } = require('node:test');
const { chromium } = require('playwright');

const root = path.resolve(__dirname, '../zarlib-gui/assets');

test('lock and unlock icons have distinct shackles at button size', async () => {
  const browser = await chromium.launch({
    headless: true,
    executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH || undefined,
  });
  try {
    const page = await browser.newPage();
    for (const theme of ['crystal', 'flat']) {
      const icons = await Promise.all(['document-decrypt.png', 'document-encrypt.png'].map(
        (name) => fs.readFile(path.join(root, theme, 'actions', name)),
      ));
      const alpha = await page.evaluate(async (images) => {
        return Promise.all(images.map(async (data) => {
          const image = new Image();
          image.src = `data:image/png;base64,${data}`;
          await image.decode();
          const canvas = document.createElement('canvas');
          canvas.width = canvas.height = 16;
          const context = canvas.getContext('2d');
          context.drawImage(image, 0, 0, 16, 16);
          return context.getImageData(13, 8, 1, 1).data[3];
        }));
      }, icons.map((icon) => icon.toString('base64')));
      assert.ok(alpha[0] < 128, `${theme}: unlocked shackle is not open`);
      assert.ok(alpha[1] > 200, `${theme}: locked shackle is not closed`);
    }
  } finally {
    await browser.close();
  }
});

test('Crystal document icons have a dark silhouette edge for contrast', async () => {
  const browser = await chromium.launch({
    headless: true,
    executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH || undefined,
  });
  try {
    const page = await browser.newPage();
    const imageBytes = await fs.readFile(path.join(root, 'crystal/actions/document-new.png'));
    const darkEdgePixels = await page.evaluate(async (data) => {
      const image = new Image();
      image.src = `data:image/png;base64,${data}`;
      await image.decode();
      const canvas = document.createElement('canvas');
      canvas.width = image.width;
      canvas.height = image.height;
      const context = canvas.getContext('2d');
      context.drawImage(image, 0, 0);
      const { data: pixels, width, height } = context.getImageData(
        0, 0, image.width, image.height,
      );
      let count = 0;
      for (let y = 1; y < height - 1; y++) {
        for (let x = 1; x < width - 1; x++) {
          const index = (y * width + x) * 4;
          const dark = pixels[index] < 45 && pixels[index + 1] < 55 &&
            pixels[index + 2] < 75 && pixels[index + 3] > 80;
          if (!dark) continue;
          const neighbors = [index - 4, index + 4, index - width * 4, index + width * 4];
          if (neighbors.some((neighbor) => pixels[neighbor + 3] < 20)) count++;
        }
      }
      return count;
    }, imageBytes.toString('base64'));
    assert.ok(darkEdgePixels >= 10, `expected a dark Crystal silhouette edge, got ${darkEdgePixels} pixels`);
  } finally {
    await browser.close();
  }
});

test('select-all icons retain dark outlines and a green check in both themes', async () => {
  const browser = await chromium.launch({
    headless: true,
    executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH || undefined,
  });
  try {
    const page = await browser.newPage();
    for (const theme of ['flat', 'crystal']) {
      const bytes = await fs.readFile(path.join(root, theme, 'actions/edit-select-all.png'));
      const stats = await page.evaluate(async (data) => {
        const image = new Image();
        image.src = `data:image/png;base64,${data}`;
        await image.decode();
        const canvas = document.createElement('canvas');
        canvas.width = image.width;
        canvas.height = image.height;
        const context = canvas.getContext('2d');
        context.drawImage(image, 0, 0);
        const pixels = context.getImageData(0, 0, image.width, image.height).data;
        let darkOutline = 0;
        let greenCheck = 0;
        for (let index = 0; index < pixels.length; index += 4) {
          const [red, green, blue, alpha] = pixels.slice(index, index + 4);
          if (alpha > 180 && red < 60 && green < 60 && blue < 60) darkOutline++;
          if (alpha > 180 && green > red * 1.15 && green > 120 && blue > 90) greenCheck++;
        }
        return { width: image.width, height: image.height, darkOutline, greenCheck };
      }, bytes.toString('base64'));
      assert.deepEqual([stats.width, stats.height], [48, 48], theme);
      assert.ok(stats.darkOutline > 70, `${theme}: dark outline is missing`);
      assert.ok(stats.greenCheck > 20, `${theme}: green check is missing`);
    }
  } finally {
    await browser.close();
  }
});

test('select-invert icons contain six boxes, alternating checks, and a right arrow', async () => {
  const browser = await chromium.launch({
    headless: true,
    executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH || undefined,
  });
  try {
    const page = await browser.newPage();
    for (const theme of ['flat', 'crystal']) {
      const bytes = await fs.readFile(path.join(root, theme, 'actions/edit-select-invert.png'));
      const stats = await page.evaluate(async (data) => {
        const image = new Image();
        image.src = `data:image/png;base64,${data}`;
        await image.decode();
        const canvas = document.createElement('canvas');
        canvas.width = image.width;
        canvas.height = image.height;
        const context = canvas.getContext('2d');
        context.drawImage(image, 0, 0);
        const pixels = context.getImageData(0, 0, image.width, image.height).data;
        const isDark = (x, y) => {
          const index = (y * image.width + x) * 4;
          return pixels[index + 3] > 180 && pixels[index] < 60 &&
            pixels[index + 1] < 60 && pixels[index + 2] < 60;
        };
        const countDark = (left, top, right, bottom) => {
          let count = 0;
          for (let y = top; y < bottom; y++) {
            for (let x = left; x < right; x++) {
              if (isDark(x, y)) count++;
            }
          }
          return count;
        };
        let dark = 0;
        for (let y = 0; y < image.height; y++) {
          for (let x = 0; x < image.width; x++) {
            if (isDark(x, y)) dark++;
          }
        }
        return {
          width: image.width,
          height: image.height,
          dark,
          topLeftCheck: countDark(2, 2, 13, 14),
          middleRightCheck: countDark(35, 18, 47, 31),
          bottomLeftCheck: countDark(2, 34, 13, 47),
          arrow: countDark(15, 19, 34, 29),
        };
      }, bytes.toString('base64'));
      assert.deepEqual([stats.width, stats.height], [48, 48], theme);
      assert.ok(stats.dark > 300, `${theme}: expected bold boxes, checkmarks, and arrow`);
      assert.ok(stats.topLeftCheck > 8, `${theme}: top-left check is missing`);
      assert.ok(stats.middleRightCheck > 8, `${theme}: middle-right check is missing`);
      assert.ok(stats.bottomLeftCheck > 8, `${theme}: bottom-left check is missing`);
      assert.ok(stats.arrow > 20, `${theme}: right arrow is missing`);
    }
  } finally {
    await browser.close();
  }
});

test('edit icons preserve the dark edit frame, blue pencil, and pale pencil body', async () => {
  const browser = await chromium.launch({
    headless: true,
    executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH || undefined,
  });
  try {
    const page = await browser.newPage();
    for (const theme of ['flat', 'crystal']) {
      const bytes = await fs.readFile(path.join(root, theme, 'actions/edit.png'));
      const stats = await page.evaluate(async (data) => {
        const image = new Image();
        image.src = `data:image/png;base64,${data}`;
        await image.decode();
        const canvas = document.createElement('canvas');
        canvas.width = image.width;
        canvas.height = image.height;
        const context = canvas.getContext('2d');
        context.drawImage(image, 0, 0);
        const pixels = context.getImageData(0, 0, image.width, image.height).data;
        let dark = 0;
        let blue = 0;
        let pale = 0;
        for (let index = 0; index < pixels.length; index += 4) {
          const [red, green, channelBlue, alpha] = pixels.slice(index, index + 4);
          if (alpha > 180 && red < 70 && green < 70 && channelBlue < 90) dark++;
          if (alpha > 180 && channelBlue > 150 && channelBlue > red * 1.3) blue++;
          if (alpha > 180 && red > 150 && green > 150 && channelBlue > 150 &&
              Math.max(red, green, channelBlue) - Math.min(red, green, channelBlue) < 40) pale++;
        }
        return { width: image.width, height: image.height, dark, blue, pale };
      }, bytes.toString('base64'));
      assert.deepEqual([stats.width, stats.height], [48, 48], theme);
      assert.ok(stats.dark > 60, `${theme}: dark frame/pencil outline is missing`);
      assert.ok(stats.blue > 30, `${theme}: blue pencil cap is missing`);
      assert.ok(stats.pale > 30, `${theme}: pale pencil body is missing`);
    }
  } finally {
    await browser.close();
  }
});

test('Flat structured-view icon shows a folder, branch, and nested entries', async () => {
  const browser = await chromium.launch({
    headless: true,
    executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH || undefined,
  });
  try {
    const page = await browser.newPage();
    {
      const bytes = await fs.readFile(path.join(root, 'flat', 'actions/view-structured.png'));
      const stats = await page.evaluate(async (data) => {
        const image = new Image();
        image.src = `data:image/png;base64,${data}`;
        await image.decode();
        const canvas = document.createElement('canvas');
        canvas.width = image.width;
        canvas.height = image.height;
        const context = canvas.getContext('2d');
        context.drawImage(image, 0, 0);
        const pixels = context.getImageData(0, 0, image.width, image.height).data;
        let dark = 0;
        let warm = 0;
        let blue = 0;
        for (let index = 0; index < pixels.length; index += 4) {
          const [red, green, channelBlue, alpha] = pixels.slice(index, index + 4);
          if (alpha > 180 && red < 90 && green < 100 && channelBlue < 120) dark++;
          if (alpha > 180 && red > green * 1.15 && green > channelBlue * 1.25) warm++;
          if (alpha > 180 && channelBlue > red * 1.2 && channelBlue > green * 1.05) blue++;
        }
        return { width: image.width, height: image.height, dark, warm, blue };
      }, bytes.toString('base64'));
      assert.deepEqual([stats.width, stats.height], [48, 48], 'flat');
      assert.ok(stats.dark > 25, 'branch lines are missing');
      assert.ok(stats.warm > 30, 'folder is missing');
      assert.ok(stats.blue > 3, 'entry markers are missing');
    }
  } finally {
    await browser.close();
  }
});

test('Flat view-mode icons match the expected compact, details, and normal patterns', async () => {
  const browser = await chromium.launch({
    headless: true,
    executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH || undefined,
  });
  try {
    const page = await browser.newPage();
    for (const [name, expected] of [
      ['view-compact', 'grid'],
      ['view-details', 'rows'],
      ['view-normal', 'tiles'],
    ]) {
      const bytes = await fs.readFile(path.join(root, 'flat', `actions/${name}.png`));
      const stats = await page.evaluate(async (data) => {
        const image = new Image();
        image.src = `data:image/png;base64,${data}`;
        await image.decode();
        const canvas = document.createElement('canvas');
        canvas.width = image.width;
        canvas.height = image.height;
        const context = canvas.getContext('2d');
        context.drawImage(image, 0, 0);
        const pixels = context.getImageData(0, 0, image.width, image.height).data;
        const occupied = [];
        for (let x = 0; x < image.width; x++) {
          let count = 0;
          for (let y = 0; y < image.height; y++) {
            if (pixels[(y * image.width + x) * 4 + 3] > 180) count++;
          }
          occupied.push(count > 0);
        }
        const runs = occupied.map((value) => value ? '1' : '0').join('').match(/1+/g) || [];
        let colorPixels = 0;
        for (let index = 0; index < pixels.length; index += 4) {
          if (pixels[index + 3] > 180 && pixels[index + 2] > pixels[index] * 1.2) colorPixels++;
        }
        return { width: image.width, height: image.height, runs: runs.length, colorPixels };
      }, bytes.toString('base64'));
      assert.deepEqual([stats.width, stats.height], [48, 48], name);
      assert.ok(stats.colorPixels > 80, `${name}: blue tile artwork is missing`);
      if (expected === 'grid') assert.ok(stats.runs >= 3, `${name}: expect separate compact columns`);
      if (expected === 'rows') assert.ok(stats.runs <= 2, `${name}: details should span rows`);
      if (expected === 'tiles') assert.ok(stats.runs >= 2, `${name}: expect separate tile columns`);
    }
  } finally {
    await browser.close();
  }
});

test('icon themes match names and sizes but have distinct visible artwork', async () => {
  const browser = await chromium.launch({
    headless: true,
    executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH || undefined,
  });
  try {
    const page = await browser.newPage();
    let count = 0;
    for (const category of ['actions', 'devices', 'mimetypes', 'places', 'status']) {
      const source = path.join(root, 'crystal', category);
      const flat = path.join(root, 'flat', category);
      const names = (await fs.readdir(source)).filter((name) => name.endsWith('.png')).sort();
      const generated = (await fs.readdir(flat)).filter((name) => name.endsWith('.png')).sort();
      assert.deepEqual(generated, names, category);
      for (const name of names) {
        const original = await fs.readFile(path.join(source, name));
        const result = await fs.readFile(path.join(flat, name));
        assert.equal(result.toString('hex', 0, 8), '89504e470d0a1a0a', name);
        assert.ok(original.readUInt32BE(16) >= 48, `${name}: width below 48`);
        assert.ok(original.readUInt32BE(20) >= 48, `${name}: height below 48`);
        assert.equal(result.readUInt32BE(16), original.readUInt32BE(16), name);
        assert.equal(result.readUInt32BE(20), original.readUInt32BE(20), name);
        const pixels = await page.evaluate(async ([crystal, flat]) => {
          async function decode(data) {
            const image = new Image();
            image.src = `data:image/png;base64,${data}`;
            await image.decode();
            const canvas = document.createElement('canvas');
            canvas.width = image.width;
            canvas.height = image.height;
            const context = canvas.getContext('2d');
            context.drawImage(image, 0, 0);
            return context.getImageData(0, 0, image.width, image.height).data;
          }
          const rgba = await decode(flat);
          const other = await decode(crystal);
          let opaque = 0;
          let transparent = 0;
          let crystalOpaque = 0;
          let crystalTransparent = 0;
          let different = 0;
          for (let i = 3; i < rgba.length; i += 4) {
            if (rgba[i] === 0) transparent++;
            if (rgba[i] > 0) opaque++;
            if (other[i] === 0) crystalTransparent++;
            if (other[i] > 0) crystalOpaque++;
            if (rgba[i] > 0 && (rgba[i - 3] !== other[i - 3] ||
                rgba[i - 2] !== other[i - 2] || rgba[i - 1] !== other[i - 1])) different++;
          }
          return { opaque, transparent, crystalOpaque, crystalTransparent, different };
        }, [original.toString('base64'), result.toString('base64')]);
        assert.ok(pixels.opaque > 0, `${name}: empty`);
        assert.ok(pixels.transparent > 0, `${name}: no transparency`);
        assert.ok(pixels.crystalOpaque > 0, `${name}: Crystal icon is empty`);
        assert.ok(pixels.crystalTransparent > 0, `${name}: Crystal icon has no transparency`);
        assert.ok(pixels.different > 0, `${name}: themes look identical`);
        if (category === 'actions' && ['dialog-close.png', 'dialog-cancel.png', 'dialog-ok.png'].includes(name)) {
          const mount = await fs.readFile(path.join(root, '../../zarmount/assets/crystal/actions', name));
          assert.deepEqual(mount, original, `${name}: zarmount icon differs`);
        }
        count++;
      }
    }
    assert.ok(count > 0);
  } finally {
    await browser.close();
  }
});
