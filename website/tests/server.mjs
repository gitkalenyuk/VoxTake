import {createServer} from 'node:http';
import {readFile, readdir} from 'node:fs/promises';
import {extname} from 'node:path';

const types = {
  '.html':'text/html; charset=utf-8', '.js':'text/javascript; charset=utf-8',
  '.css':'text/css; charset=utf-8', '.woff2':'font/woff2', '.png':'image/png',
  '.webp':'image/webp', '.svg':'image/svg+xml', '.txt':'text/plain; charset=utf-8',
};

// Mirror the project URL. Only regular, public files from the build are served.
export async function serve(port = 0) {
  const root = new URL('../../dist-pages/', import.meta.url);
  const routes = new Map();
  for (const prefix of ['', 'assets/']) {
    const list = await readdir(new URL(prefix,root), {withFileTypes:true});
    for (const entry of list) {
      if (!entry.isFile() || !Object.hasOwn(types,extname(entry.name))) continue;
      const key = prefix + entry.name;
      routes.set('/VoxTake/' + key, new URL(key, root));
    }
  }
  routes.set('/VoxTake/', routes.get('/VoxTake/index.html'));
  const server = createServer(async (req,res) => {
    const key = req.url.split('?')[0];
    const file = routes.get(key);
    if (!file || !['GET','HEAD'].includes(req.method)) { res.writeHead(404).end(); return; }
    try {
      const bytes = await readFile(file);
      res.writeHead(200, {'Content-Type': types[extname(file.pathname)], 'Cache-Control':'no-store'});
      res.end(bytes);
    } catch { res.writeHead(500).end(); }
  });
  await new Promise((ok,fail) => {
    server.once('error',fail);
    server.listen(port, '127.0.0.1', ok);
  });
  return {url:'http://127.0.0.1:' + server.address().port + '/VoxTake/', close:()=>server.close()};
}
export default async function setup() { const app = await serve(1445); return app.close; }
