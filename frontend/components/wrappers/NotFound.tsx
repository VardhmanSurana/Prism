import React, { useState } from 'react';
import { Link } from 'react-router-dom';
import { Search } from 'lucide-react';

interface NotFoundProps {
  /** Primary heading. */
  title?: string;
  /** Supporting copy under the divider. */
  description?: string;
  /**
   * Overrides the default "Back to Home" client-side navigation.
   * Useful when the router itself cannot recover (e.g. a failed dynamic
   * import), where a full page load is required.
   */
  onBackHome?: () => void;
  /**
   * When provided, renders a library search field and hands the trimmed query
   * back to the caller, which navigates to the gallery and applies the filter.
   */
  onSearch?: (query: string) => void;
  /**
   * Render navigation as full page loads instead of client-side transitions.
   * Required inside the error boundary, which stays in its error state until
   * the page is reloaded.
   */
  hardNavigation?: boolean;
}

/**
 * SUGGESTED_DESTINATIONS - A short set of routes covering the most likely
 * intent of someone who landed on a missing page.
 */
const SUGGESTED_DESTINATIONS: ReadonlyArray<{ label: string; to: string }> = [
  { label: 'Gallery', to: '/' },
  { label: 'Albums', to: '/albums' },
  { label: 'Explore', to: '/explore' },
  { label: 'Dashboard', to: '/dashboard' },
];

const DESTINATION_LINK_CLASS =
  'px-3 py-1.5 rounded-full border border-white/10 bg-white/5 text-gray-400 hover:bg-white/10 hover:text-white transition-colors';

/**
 * ArrowIcon - Trailing arrow used by the "Back to Home" action.
 */
const ArrowIcon: React.FC = () => (
  <svg
    className="group-hover:translate-x-0.5 transition"
    width="22"
    height="22"
    viewBox="0 0 22 22"
    fill="none"
    xmlns="http://www.w3.org/2000/svg"
    aria-hidden="true"
  >
    <path
      d="M4.583 11h12.833m0 0L11 4.584M17.416 11 11 17.417"
      stroke="#1E1E1E"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
    />
  </svg>
);

/**
 * NotFound - 404 screen shown for unknown routes and unloadable modules.
 */
export const NotFound: React.FC<NotFoundProps> = ({
  title = '404 Not Found',
  description = 'The page you are looking for does not exist or has been moved.',
  onBackHome,
  onSearch,
  hardNavigation = false,
}) => {
  const [query, setQuery] = useState('');

  const backButtonClassName =
    'group flex items-center gap-1 bg-white hover:bg-gray-200 px-7 py-2.5 text-gray-800 rounded-full mt-10 font-medium active:scale-95 transition-all';

  const handleSearch = (event: React.FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const trimmed = query.trim();
    if (trimmed && onSearch) {
      onSearch(trimmed);
    }
  };

  return (
    <div className="flex flex-col items-center justify-center text-sm max-md:px-4 py-20">
      <h1 className="text-4xl md:text-5xl font-bold bg-gradient-to-r from-white to-gray-500 bg-clip-text text-transparent text-center">
        {title}
      </h1>
      <div className="h-px w-80 max-w-[80%] rounded bg-gradient-to-r from-gray-400 to-gray-800 my-5 md:my-7" />
      <p className="md:text-xl text-gray-400 max-w-lg text-center">{description}</p>

      {onSearch && (
        <form onSubmit={handleSearch} role="search" className="mt-8 w-full max-w-md px-2">
          <div className="relative flex items-center">
            <Search className="absolute left-4 h-4 w-4 text-gray-500 pointer-events-none" aria-hidden="true" />
            <input
              type="search"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder="Search your library..."
              aria-label="Search your library"
              className="w-full h-11 pl-11 pr-28 rounded-full bg-[#1c1917] border border-[#292524] text-sm text-[#f5f5f4] placeholder:text-[#78716c] focus:outline-none focus:border-[#57534e] focus:ring-1 focus:ring-[#78716c]/40"
            />
            <button
              type="submit"
              className="absolute right-1.5 h-8 px-4 rounded-full bg-white hover:bg-gray-200 text-xs font-semibold text-gray-800 active:scale-95 transition-all"
            >
              Search
            </button>
          </div>
        </form>
      )}

      {onBackHome ? (
        <button type="button" onClick={onBackHome} className={backButtonClassName}>
          Back to Home
          <ArrowIcon />
        </button>
      ) : hardNavigation ? (
        <a href="/" className={backButtonClassName}>
          Back to Home
          <ArrowIcon />
        </a>
      ) : (
        <Link to="/" className={backButtonClassName}>
          Back to Home
          <ArrowIcon />
        </Link>
      )}

      <nav aria-label="Suggested pages" className="mt-8 flex flex-wrap items-center justify-center gap-2 text-xs">
        <span className="text-gray-500">Popular:</span>
        {SUGGESTED_DESTINATIONS.map(({ label, to }) =>
          hardNavigation ? (
            <a key={to} href={to} className={DESTINATION_LINK_CLASS}>
              {label}
            </a>
          ) : (
            <Link key={to} to={to} className={DESTINATION_LINK_CLASS}>
              {label}
            </Link>
          )
        )}
      </nav>
    </div>
  );
};
