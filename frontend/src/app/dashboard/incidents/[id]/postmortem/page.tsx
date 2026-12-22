import { PostmortemView } from 'src/sections/incident/view';

// ----------------------------------------------------------------------

export const metadata = { title: 'Postmortem' };

type Props = { params: Promise<{ id: string }> };

export default async function PostmortemPage({ params }: Props) {
  const { id } = await params;
  return <PostmortemView id={id} />;
}
