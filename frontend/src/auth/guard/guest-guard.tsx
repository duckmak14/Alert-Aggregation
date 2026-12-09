'use client';

import { useEffect } from 'react';

import { useRouter, useSearchParams } from 'src/routes/hooks';

import { PATH_AFTER_LOGIN } from 'src/config-global';

import { SplashScreen } from 'src/components/loading-screen';

import { useAuthContext } from '../hooks';

// ----------------------------------------------------------------------

type Props = {
  children: React.ReactNode;
};

export default function GuestGuard({ children }: Props) {
  const router = useRouter();
  const searchParams = useSearchParams();
  const { loading, authenticated } = useAuthContext();

  const returnTo = searchParams.get('returnTo') || PATH_AFTER_LOGIN;

  useEffect(() => {
    if (!loading && authenticated) {
      router.replace(returnTo);
    }
  }, [loading, authenticated, returnTo, router]);

  if (loading || authenticated) {
    return <SplashScreen />;
  }

  return <>{children}</>;
}
