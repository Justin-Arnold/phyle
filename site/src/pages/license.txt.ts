import notice from '../../../NOTICE?raw';
import license from '../../../LICENSE?raw';

// Keep Preview's terms with the build, even if the branch has moved on.
export function GET() {
	return new Response(notice + '\n' + license, {
		headers: { 'Content-Type': 'text/plain; charset=utf-8' },
	});
}
