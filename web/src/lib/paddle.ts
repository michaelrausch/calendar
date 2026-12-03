/** Paddle.js, which draws the payment form. Loaded only when a checkout is being opened. */

const SRC = 'https://cdn.paddle.com/paddle/v2/paddle.js';

interface PaddleJs {
	Environment: { set: (env: 'sandbox') => void };
	Initialize: (options: { token: string; eventCallback?: (event: { name?: string }) => void }) => void;
}

declare global {
	interface Window {
		Paddle?: PaddleJs;
	}
}

let loading: Promise<PaddleJs> | null = null;

function loadScript(): Promise<PaddleJs> {
	loading ??= new Promise((resolve, reject) => {
		const script = document.createElement('script');
		script.src = SRC;
		script.onload = () => (window.Paddle ? resolve(window.Paddle) : reject(new Error('Paddle.js did not start')));
		script.onerror = () => reject(new Error('Could not load the payment form. Check your connection and try again.'));
		document.head.append(script);
	});
	return loading;
}

/** The transaction Paddle sends people back with: `https://…/?_ptxn=txn_…`. */
export const pendingTransaction = (search = location.search) => new URLSearchParams(search).get('_ptxn');

/**
 * Start Paddle.js. With `_ptxn` in the address it opens the checkout for that
 * transaction by itself; `onCompleted` is called once the payment goes through.
 */
export async function startPaddle(token: string, sandbox: boolean, onCompleted: () => void) {
	const paddle = await loadScript();
	if (sandbox) paddle.Environment.set('sandbox');
	paddle.Initialize({
		token,
		eventCallback: (event) => {
			if (event.name === 'checkout.completed') onCompleted();
		}
	});
}
