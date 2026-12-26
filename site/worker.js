// Gives out files that are not on the page, from private storage. The names there start with a long
// random part, so only someone who was given a link has it. Nothing here lists them.
export default {
  async fetch(request, env) {
    const missing = () => new Response('Not found', { status: 404 });
    const key = new URL(request.url).pathname.match(/^\/get\/([0-9a-f]{32}\/[\w.-]+)$/)?.[1];
    if (!key) return missing();
    if (request.method !== 'GET' && request.method !== 'HEAD') {
      return new Response('Method not allowed', { status: 405, headers: { Allow: 'GET, HEAD' } });
    }
    const file = request.method === 'HEAD' ? await env.FILES.head(key) : await env.FILES.get(key);
    if (!file) return missing();
    return new Response(file.body ?? null, {
      headers: {
        'Content-Type': 'application/zip',
        'Content-Length': file.size,
        'Content-Disposition': `attachment; filename="${key.split('/')[1]}"`,
        'Cache-Control': 'private, no-store',
        'X-Content-Type-Options': 'nosniff',
        'Strict-Transport-Security': 'max-age=31536000',
        'X-Robots-Tag': 'noindex',
      },
    });
  },
};
