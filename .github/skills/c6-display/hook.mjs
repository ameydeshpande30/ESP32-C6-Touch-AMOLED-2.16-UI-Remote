import { readFileSync } from 'node:fs';
import { request } from 'node:http';

const args = process.argv.slice(2);
const print = args.at(-1) === '--print';
if (print) args.pop();
const [event, id, progress] = args;
if (!/^[a-z][a-z0-9_-]{0,11}$/.test(id ?? '') ||
    !['attention', 'build', 'complete', 'done'].includes(event) ||
    args.length > 3 || (progress !== undefined &&
      (event !== 'build' || !/^(?:100|[1-9]?\d)$/.test(progress)))) {
  throw new Error('Usage: hook.mjs attention|build|complete|done APP_ID [BUILD_PERCENT] [--print]');
}

function payload() {
  if (event === 'done') return { version: 1, remove: id };
  const file = event === 'build' ? 'dashboard.json' : `${event}.json`;
  const screen = JSON.parse(readFileSync(new URL(`../../../examples/${file}`, import.meta.url), 'utf8'));
  if (event !== 'build') {
    screen.app = { id, lifetime: 'timed', seconds: event === 'attention' ? 300 : 10 };
  } else {
    screen.app = { id, lifetime: 'activity' };
    const { widgets } = screen;
    const label = widgets.find(w => w.type === 'text' && w.text.endsWith('%'));
    if (progress === undefined) {
      screen.widgets = widgets.filter(w => w !== label && w.type !== 'progress');
    } else {
      label.text = `${progress}%`;
      widgets.find(w => w.type === 'progress').value = Number(progress);
    }
  }
  return screen;
}

const body = JSON.stringify(payload());
if (print) {
  console.log(body);
  process.exit(0);
}

const token = process.env.C6_STUDIO_TOKEN;
if (!token || /[\r\n]/.test(token)) throw new Error('Configure C6_STUDIO_TOKEN privately.');
const req = request('http://127.0.0.1:47832/v1/screen', {
  method: 'POST',
  agent: false,
  headers: {
    Authorization: `Bearer ${token}`,
    'Content-Type': 'application/json',
    'Content-Length': Buffer.byteLength(body),
  },
  signal: AbortSignal.timeout(60000),
}, res => {
  let reply = '';
  res.setEncoding('utf8');
  res.on('data', chunk => { reply += chunk; });
  res.on('error', failed);
  res.on('end', () => {
    try {
      if (res.statusCode === 200 && JSON.parse(reply)?.applied === true) {
        console.log('Screen acknowledged.');
        return;
      }
    } catch { /* An invalid response is not an acknowledgement. */ }
    failed();
  });
  res.resume();
});
function failed() {
  console.error('No acknowledgement. Check C6 Studio before retrying.');
  process.exitCode = 1;
}
req.on('error', failed);
req.end(body);
