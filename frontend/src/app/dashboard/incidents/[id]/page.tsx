import { IncidentDetailsView } from 'src/sections/incident/view';

// ----------------------------------------------------------------------

export const metadata = { title: 'Incident' };

type Props = { params: Promise<{ id: string }> };

export default async function IncidentDetailsPage({ params }: Props) {
  const { id } = await params;
  return <IncidentDetailsView id={id} />;
}
