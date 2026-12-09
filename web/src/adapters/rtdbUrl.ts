/**
 * Appends an RTDB `.json` resource path onto `rtdbUrl` while preserving query parameters (such as `?ns=`).
 */
export function buildRtdbEndpointUrl(rtdbUrl: string, jsonPath: string): string {
  const url = new URL(rtdbUrl);
  const basePath = url.pathname.replace(/\/+$/u, '');
  const cleanSegment = jsonPath.replace(/^\/+/u, '');
  url.pathname = cleanSegment.length > 0 ? `${basePath}/${cleanSegment}` : `${basePath}/`;
  return url.toString();
}
