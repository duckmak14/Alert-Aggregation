'use client';

import { useEffect } from 'react';

import { paths } from 'src/routes/paths';
import { useRouter, usePathname } from 'src/routes/hooks';

import { SplashScreen } from 'src/components/loading-screen';

import { useAuthContext } from '../hooks';

// ----------------------------------------------------------------------

type Props = {
  children: React.ReactNode;
};

export default function AuthGuard({ children }: Props) {
  const router = useRouter();
  const pathname = usePathname();
  const { loading, authenticated } = useAuthContext();

  useEffect(() => {
    if (!loading && !authenticated) {
      const returnTo = new URLSearchParams({ returnTo: pathname }).toString();
      router.replace(`${paths.auth.login}?${returnTo}`);
    }
  }, [loading, authenticated, pathname, router]);

  if (loading || !authenticated) {
    return <SplashScreen />;
  }

  return <>{children}</>;
}
