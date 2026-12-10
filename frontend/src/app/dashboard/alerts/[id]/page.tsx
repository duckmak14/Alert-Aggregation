import { AlertDetailsView } from 'src/sections/alert/view';

// ----------------------------------------------------------------------

export const metadata = { title: 'Alert Group' };

type Props = { params: Promise<{ id: string }> };

export default async function AlertDetailsPage({ params }: Props) {
  const { id } = await params;
  return <AlertDetailsView id={id} />;
}
