import { CONFIG } from 'src/config-global';

import { OncallListView } from 'src/sections/oncall/view';

// ----------------------------------------------------------------------

export const metadata = { title: CONFIG.showOncallSchedules ? 'Lịch trực' : 'Escalation' };

export default function OncallPage() {
  return <OncallListView />;
}
