import { createServer } from "vite";

export default async function startPreview() {
  const server = await createServer({
    server: { host: "127.0.0.1", port: 1439, strictPort: true, hmr: false },
    logLevel: "error",
  });
  await server.listen();
  return () => server.close();
}
