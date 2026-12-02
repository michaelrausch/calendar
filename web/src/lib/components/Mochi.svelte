<!--
	Mochi, the assistant: a small, chubby plush creature in a furry cream hood,
	with big shiny eyes and rosy cheeks. When idle Mochi breathes, blinks and now
	and then does something (looks around, tilts, hops, wiggles, waves). `mood`
	shows what the assistant is doing: thinking while it answers, happy just after.
-->
<script lang="ts">
	type Mood = 'idle' | 'thinking' | 'happy';
	let { size = 48, mood = 'idle' }: { size?: number; mood?: Mood } = $props();

	// Several Mochis can be on the page at once: each needs its own ids.
	const uid = $props.id();
	const id = (name: string) => `mochi-${uid}-${name}`;
	const url = (name: string) => `url(#${id(name)})`;

	/** Little things Mochi does now and then when idle, and how long each takes (ms). */
	const acts = {
		'look-left': 1600,
		'look-right': 1600,
		'look-up': 1400,
		tilt: 1800,
		hop: 900,
		wiggle: 1000,
		wave: 1800,
		squish: 900,
		blink2: 700
	} as const;
	type Act = keyof typeof acts;
	let act = $state<Act | ''>('');

	$effect(() => {
		if (mood !== 'idle') return;
		if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
		const names = Object.keys(acts) as Act[];
		let timer: ReturnType<typeof setTimeout>;
		let last: Act | '' = '';
		const next = () => {
			timer = setTimeout(
				() => {
					let pick: Act;
					do pick = names[Math.floor(Math.random() * names.length)];
					while (pick === last);
					last = act = pick;
					timer = setTimeout(() => {
						act = '';
						next();
					}, acts[pick]);
				},
				1800 + Math.random() * 3200
			);
		};
		next();
		return () => {
			clearTimeout(timer);
			act = '';
		};
	});

	const body =
		'M60 12C34 12 21 31 21 56c0 10-3 24-3 40 0 23 18 35 42 35s42-12 42-35c0-16-3-30-3-40C99 31 86 12 60 12Z';
	const armLeft = 'M28 68c-9 6-14 22-13 33 .5 8 9 9 12 1.5C30 94 32 82 34 74Z';
	const armRight = 'M92 68c9 6 14 22 13 33-.5 8-9 9-12 1.5C90 94 88 82 86 74Z';
	const heart = 'M0 3C0 0 4-1 5 2c1-3 5-3 5 1 0 4-5 7-5 7S0 7 0 3Z';
</script>

<svg
	class="mochi {mood} {act}"
	width={(size * 120) / 140}
	height={size}
	viewBox="0 0 120 140"
	aria-hidden="true"
>
	<defs>
		<!-- Fuzzy edges and a fine fur texture. -->
		<filter id={id('fur')} x="-10%" y="-10%" width="120%" height="120%">
			<feTurbulence type="fractalNoise" baseFrequency="0.9" numOctaves="2" seed="3" result="n" />
			<feDisplacementMap in="SourceGraphic" in2="n" scale="3" xChannelSelector="R" yChannelSelector="G" result="d" />
			<feTurbulence type="fractalNoise" baseFrequency="2.2" numOctaves="2" seed="8" result="fine" />
			<feColorMatrix
				in="fine"
				type="matrix"
				values="0 0 0 0 0.42  0 0 0 0 0.33  0 0 0 0 0.24  0.7 0 0 0 -0.3"
				result="speck"
			/>
			<feComposite in="speck" in2="d" operator="in" result="tex" />
			<feMerge><feMergeNode in="d" /><feMergeNode in="tex" /></feMerge>
		</filter>
		<filter id={id('soft')} x="-50%" y="-50%" width="200%" height="200%">
			<feGaussianBlur stdDeviation="2.4" />
		</filter>
		<filter id={id('blur')} x="-50%" y="-50%" width="200%" height="200%">
			<feGaussianBlur stdDeviation="1.6" />
		</filter>

		<radialGradient id={id('coat')} cx="0.38" cy="0.22" r="0.9">
			<stop offset="0" stop-color="#fffcf6" />
			<stop offset="0.55" stop-color="#f4eadb" />
			<stop offset="1" stop-color="#d3bf9f" />
		</radialGradient>
		<linearGradient id={id('dusk')} x1="0" y1="0" x2="0" y2="1">
			<stop offset="0.6" stop-color="#5a4630" stop-opacity="0" />
			<stop offset="1" stop-color="#5a4630" stop-opacity="0.3" />
		</linearGradient>
		<radialGradient id={id('mitten')} cx="0.4" cy="0.25" r="0.9">
			<stop offset="0" stop-color="#fffaf2" />
			<stop offset="0.6" stop-color="#f0e4d0" />
			<stop offset="1" stop-color="#d1bc9c" />
		</radialGradient>
		<radialGradient id={id('skin')} cx="0.5" cy="0.6" r="0.62">
			<stop offset="0" stop-color="#fff2e8" />
			<stop offset="0.75" stop-color="#fbe0d0" />
			<stop offset="1" stop-color="#efc8b2" />
		</radialGradient>
		<!-- The hood's edge overhangs the face and shades its top. -->
		<linearGradient id={id('overhang')} x1="0" y1="0" x2="0" y2="1">
			<stop offset="0" stop-color="#6b4a33" stop-opacity="0.28" />
			<stop offset="0.3" stop-color="#6b4a33" stop-opacity="0" />
		</linearGradient>
		<radialGradient id={id('eye')} cx="0.4" cy="0.35" r="0.75">
			<stop offset="0" stop-color="#4a3c35" />
			<stop offset="1" stop-color="#110d0b" />
		</radialGradient>
	</defs>

	<ellipse class="shadow" cx="60" cy="134" rx="30" ry="3.5" fill="#000" opacity="0.2" filter={url('soft')} />

	<g class="hop">
		<g class="squash">
			<g class="sway">
				<!-- coat -->
				<g filter={url('fur')}>
					<ellipse cx="45" cy="129" rx="10" ry="5.5" fill={url('mitten')} />
					<ellipse cx="75" cy="129" rx="10" ry="5.5" fill={url('mitten')} />
					<path d={body} fill={url('coat')} />
					<path d={body} fill={url('dusk')} />
					<path d="M33 72c-5 9-8 20-7 30" stroke="#7a6448" stroke-width="5" opacity="0.22" fill="none" filter={url('soft')} />
					<path d="M87 72c5 9 8 20 7 30" stroke="#7a6448" stroke-width="5" opacity="0.22" fill="none" filter={url('soft')} />
					<g class="arm left"><path d={armLeft} fill={url('mitten')} /></g>
					<g class="arm right"><path d={armRight} fill={url('mitten')} /></g>
				</g>

				<!-- face, set into the hood -->
				<g class="face">
					<ellipse cx="60" cy="52" rx="30.5" ry="25.5" fill="#8c7356" opacity="0.4" filter={url('blur')} />
					<ellipse cx="60" cy="52" rx="28" ry="23" fill={url('skin')} />
					<ellipse cx="60" cy="52" rx="28" ry="23" fill={url('overhang')} />
					<ellipse cx="54" cy="39" rx="10" ry="4" fill="#fff" opacity="0.4" filter={url('blur')} />

					<g class="features">
						<ellipse class="blush" cx="41.5" cy="60" rx="6.5" ry="3.8" fill="#f2878a" filter={url('blur')} />
						<ellipse class="blush" cx="78.5" cy="60" rx="6.5" ry="3.8" fill="#f2878a" filter={url('blur')} />

						<g class="eyes open">
							<g class="eye">
								<ellipse cx="49" cy="53" rx="4.4" ry="4.9" fill={url('eye')} />
								<circle cx="50.6" cy="51" r="1.6" fill="#fff" />
								<circle cx="47.6" cy="55.4" r="0.7" fill="#fff" opacity="0.85" />
							</g>
							<g class="eye">
								<ellipse cx="71" cy="53" rx="4.4" ry="4.9" fill={url('eye')} />
								<circle cx="72.6" cy="51" r="1.6" fill="#fff" />
								<circle cx="69.6" cy="55.4" r="0.7" fill="#fff" opacity="0.85" />
							</g>
						</g>
						<g class="eyes closed" stroke="#241b16" stroke-width="1.8" stroke-linecap="round" fill="none">
							<path d="M44.5 54.5q4.5-5.5 9 0" />
							<path d="M66.5 54.5q4.5-5.5 9 0" />
						</g>

						<path class="mouth smile" d="M57.2 60.4q2.8 2.6 5.6 0" stroke="#2a211c" stroke-width="1.5" stroke-linecap="round" fill="none" />
						<path class="mouth open" d="M56.6 59.6q3.4 0 6.8 0q-.4 4.6-3.4 4.6t-3.4-4.6Z" fill="#7a3632" />
						<ellipse class="mouth o" cx="60" cy="61.2" rx="1.7" ry="2" fill="#7a3632" />
					</g>
				</g>
			</g>
		</g>
	</g>

	<!-- happy: little hearts; thinking: dots -->
	<g class="hearts" fill="#f07b86">
		<path class="h1" d={heart} transform="translate(92 26) scale(0.9)" />
		<path class="h2" d={heart} transform="translate(16 34) scale(0.65)" />
	</g>
	<g class="dots" fill="#b9a587">
		<circle cx="88" cy="14" r="2.6" />
		<circle cx="97" cy="10" r="3.1" />
		<circle cx="107" cy="7" r="3.6" />
	</g>
</svg>

<style>
	.mochi {
		flex: none;
		display: block;
		overflow: visible;
	}
	g {
		transition: transform 0.45s cubic-bezier(0.3, 1.4, 0.5, 1);
	}

	/* ---- always: breathing, blinking ---- */
	.squash {
		transform-origin: 60px 132px;
		animation: breathe 3.4s ease-in-out infinite;
	}
	.eyes.open {
		transform-box: fill-box;
		transform-origin: center;
		animation: blink 5s infinite;
	}
	.eyes.closed,
	.mouth.open,
	.mouth.o,
	.hearts path,
	.dots circle {
		opacity: 0;
	}
	.blush {
		opacity: 0.55;
		transition: opacity 0.4s;
	}
	.hop {
		transform-origin: 60px 132px;
	}
	.sway {
		transform-origin: 60px 132px;
	}
	.arm.left {
		transform-origin: 30px 70px;
	}
	.arm.right {
		transform-origin: 90px 70px;
	}

	/* ---- idle acts ---- */
	.look-left .features {
		transform: translate(-3.5px, 0.5px);
	}
	.look-right .features {
		transform: translate(3.5px, 0.5px);
	}
	.look-left .face,
	.look-right .face {
		transition-delay: 0.05s;
	}
	.look-up .features {
		transform: translate(1px, -2.5px);
	}
	.tilt .sway {
		transform: rotate(-7deg);
	}
	.tilt .features {
		transform: translate(-1.5px, 0);
	}
	.hop .hop,
	.mochi.hop > .hop {
		animation: hop 0.9s cubic-bezier(0.3, 0.7, 0.4, 1);
	}
	.mochi.hop .shadow {
		animation: shadow 0.9s ease;
	}
	.wiggle .sway {
		animation: wiggle 1s ease-in-out;
	}
	.squish .squash {
		animation: squish 0.9s ease;
	}
	.squish .mouth.smile {
		opacity: 0;
	}
	.squish .mouth.o {
		opacity: 1;
	}
	.blink2 .eyes.open {
		animation: blink2 0.7s;
	}
	.wave .arm.right,
	:global(:hover) > .mochi .arm.right {
		animation: wave 1.8s ease-in-out;
	}
	:global(:hover) > .mochi > .hop {
		animation: hop 0.9s cubic-bezier(0.3, 0.7, 0.4, 1);
	}
	:global(:hover) > .mochi .eyes.open,
	.wave .eyes.open {
		opacity: 0;
		animation: none;
	}
	:global(:hover) > .mochi .eyes.closed,
	.wave .eyes.closed {
		opacity: 1;
	}
	:global(:hover) > .mochi .blush {
		opacity: 0.85;
	}

	/* ---- thinking: eyes up, rocking, dots ---- */
	.thinking .features {
		transform: translate(2.5px, -2.5px);
	}
	.thinking .sway {
		animation: rock 1.6s ease-in-out infinite;
	}
	.thinking .arm.left {
		transform: rotate(28deg);
	}
	.thinking .mouth.smile {
		opacity: 0;
	}
	.thinking .mouth.o {
		opacity: 1;
		transform: translateX(2px) scale(0.8);
	}
	.thinking .dots circle {
		animation: dot 1.4s ease-in-out infinite;
	}
	.thinking .dots circle:nth-child(2) {
		animation-delay: 0.2s;
	}
	.thinking .dots circle:nth-child(3) {
		animation-delay: 0.4s;
	}

	/* ---- happy: bounce, arms up, ^^ eyes, hearts ---- */
	.happy > .hop {
		animation: hop 0.7s cubic-bezier(0.3, 0.7, 0.4, 1) 2;
	}
	.happy .arm.left {
		transform: rotate(130deg);
	}
	.happy .arm.right {
		transform: rotate(-130deg);
	}
	.happy .eyes.open {
		opacity: 0;
		animation: none;
	}
	.happy .eyes.closed,
	.happy .mouth.open {
		opacity: 1;
	}
	.happy .mouth.smile {
		opacity: 0;
	}
	.happy .blush {
		opacity: 0.9;
	}
	.happy .hearts path {
		animation: float 1.6s ease-out forwards;
	}
	.happy .hearts .h2 {
		animation-delay: 0.3s;
	}

	@keyframes breathe {
		50% {
			transform: scale(1.015, 0.98);
		}
	}
	@keyframes blink {
		0%,
		94%,
		100% {
			transform: scaleY(1);
		}
		97% {
			transform: scaleY(0.08);
		}
	}
	@keyframes blink2 {
		0%,
		100% {
			transform: scaleY(1);
		}
		20%,
		60% {
			transform: scaleY(0.08);
		}
		40% {
			transform: scaleY(1);
		}
	}
	@keyframes hop {
		0%,
		100% {
			transform: translateY(0) scale(1, 1);
		}
		15% {
			transform: translateY(0) scale(1.08, 0.9);
		}
		45% {
			transform: translateY(-14px) scale(0.95, 1.06);
		}
		75% {
			transform: translateY(0) scale(1.06, 0.93);
		}
	}
	@keyframes shadow {
		45% {
			transform: scale(0.7);
			opacity: 0.1;
		}
	}
	@keyframes wiggle {
		20% {
			transform: rotate(-6deg);
		}
		45% {
			transform: rotate(5deg);
		}
		70% {
			transform: rotate(-3deg);
		}
	}
	@keyframes squish {
		30% {
			transform: scale(1.1, 0.88);
		}
		60% {
			transform: scale(0.96, 1.04);
		}
	}
	@keyframes wave {
		15%,
		85% {
			transform: rotate(-150deg);
		}
		35%,
		65% {
			transform: rotate(-125deg);
		}
		50% {
			transform: rotate(-160deg);
		}
	}
	@keyframes rock {
		0%,
		100% {
			transform: rotate(-3deg);
		}
		50% {
			transform: rotate(3deg);
		}
	}
	@keyframes dot {
		0%,
		100% {
			opacity: 0.2;
			transform: translateY(0);
		}
		50% {
			opacity: 1;
			transform: translateY(-2px);
		}
	}
	@keyframes float {
		0% {
			opacity: 0;
			translate: 0 6px;
		}
		25% {
			opacity: 1;
		}
		100% {
			opacity: 0;
			translate: 0 -14px;
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.mochi *,
		.mochi {
			animation: none !important;
			transition: none !important;
		}
	}
</style>
