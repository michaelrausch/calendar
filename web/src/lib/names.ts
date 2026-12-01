/** The first word of a display name ("Michael" from "Michael Rausch"); `''` if none. */
export function firstName(name: string | null | undefined): string {
	return name?.trim().split(/\s+/)[0] ?? '';
}

/** Up to two capital initials from the words of `text`, split on `separators`. */
export function initials(text: string, separators: RegExp = /\s+/): string {
	return text
		.split(separators)
		.filter(Boolean)
		.slice(0, 2)
		.map((w) => w[0]!.toUpperCase())
		.join('');
}
