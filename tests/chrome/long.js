// A PDF of many sheets in a window, of which only a part can be read at once.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

export const isReal = true;
export const settings = ['--windows'];

const [SHEETS, LINES] = [300, 40];
/** Every line tells its sheet. */
function pdf() {
  const kids = Array.from({ length: SHEETS }, (_, i) => `${4 + 2 * i} 0 R`).join(' ');
  const objects = ['<< /Type /Catalog /Pages 2 0 R >>', `<< /Type /Pages /Count ${SHEETS} /Kids [${kids}] >>`, '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>'];
  for (let sheet = 1; sheet <= SHEETS; sheet++) {
    const lines = Array.from({ length: LINES }, (_, i) => `(Sheet ${sheet} line ${i + 1} of this long text) Tj T*`).join('\n');
    const text = `BT /F1 12 Tf 17 TL 72 760 Td\n${lines}\nET`;
    objects.push(`<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents ${5 + 2 * (sheet - 1)} 0 R >>`);
    objects.push(`<< /Length ${text.length} >>\nstream\n${text}\nendstream`);
  }
  let all = '%PDF-1.4\n';
  const places = objects.map((object, i) => {
    const place = all.length;
    all += `${i + 1} 0 obj\n${object}\nendobj\n`;
    return `${String(place).padStart(10, '0')} 00000 n \n`;
  });
  return `${all}xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${places.join('')}trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${all.length}\n%%EOF\n`;
}

export default async t => {
  const { agent, devtools, ok, page, sleep, until, user } = t;
  const folder = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'cu-files-')));
  try {
    const file = path.join(folder, 'long.pdf');
    fs.writeFileSync(file, pdf());
    agent.say(['“long.pdf”', true], ['“Google Chrome” uygulamasını', true], ['use “Google Chrome”', true]);
    await devtools('Page.navigate', { url: pathToFileURL(file).href }, await page(user));
    await sleep(1500);
    const sheets = r => [...new Set((r.texts ?? []).map(text => /^Sheet (\d+) line/.exec(text)?.[1]).filter(Boolean).map(Number))];
    const told = r => ({ sheets: sheets(r), texts: r.texts?.length, controls: r.controls?.length, note: r.note, left: r.pages_left_out, error: r.error, ms: r.ms });
    const first = await agent.call('look', {});
    ok('the first sheet is read', sheets(first)[0] === 1 && first.texts.join(' ').includes('Sheet 1 line 40 of'), told(first));
    ok('and it is told that there is more', /300 pages/.test(first.pages_left_out), told(first));
    agent.say(['press return', true], ['“Google Chrome” uygulamasını', true], ['use “Google Chrome”', true]);
    const goes = async number => agent.call('do', { steps: [{ fill: { 'Page number': String(number) } }, { key: 'return' }] });
    /** Chrome describes the sheets one after the other. */
    const reads = async number => {
      let r = await goes(number);
      const error = r.error;
      await until(`sheet ${number}`, async () => sheets(r)[0] === number || !(r = await agent.call('look', {})), 30_000).catch(() => {});
      ok(`sheet ${number} is read once it is in view`, !error && sheets(r)[0] === number && sheets(r).includes(number + 1), error, told(r));
    };
    await reads(30);
    await reads(12);
    await reads(150);
  } finally {
    fs.rmSync(folder, { recursive: true, force: true });
  }
};
