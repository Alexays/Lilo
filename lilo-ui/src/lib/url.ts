/** Lowercased host (with port) of a URL, `www.` stripped; null when unparsable. */
export function hostOf(url: string | undefined): string | null {
	if (!url || !url.trim()) return null;
	const candidate = url.includes("://") ? url : `https://${url}`;
	try {
		const parsed = new URL(candidate).host.toLowerCase();
		const cleaned = parsed.startsWith("www.") ? parsed.slice(4) : parsed;
		return cleaned || null;
	} catch {
		return null;
	}
}

/** A URL's site as lilo-core keys favicons: its host, port kept, lowercased, `www.` stripped; empty without a scheme. */
export function siteOf(url: string): string {
	const at = url.indexOf("://");
	if (at < 0) return "";
	const rest = url.slice(at + 3);
	const end = rest.search(/[/?#]/);
	const authority = end < 0 ? rest : rest.slice(0, end);
	const host = authority.slice(authority.lastIndexOf("@") + 1).toLowerCase();
	return host.startsWith("www.") ? host.slice(4) : host;
}

/** Compare URLs ignoring scheme-less input, case, trailing slash and fragment. */
export function normalizeURLForMatch(url: string): string {
	const candidate = url.includes("://") ? url : `https://${url}`;
	try {
		const parsed = new URL(candidate);
		parsed.hash = "";
		let normalized = parsed.toString().toLowerCase();
		if (normalized.endsWith("/")) normalized = normalized.slice(0, -1);
		return normalized;
	} catch {
		return url.toLowerCase();
	}
}
