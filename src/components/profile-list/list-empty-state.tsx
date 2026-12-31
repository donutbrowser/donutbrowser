import type { ProfileList } from "@/components/profile-list/use-profile-list";
import { ProfilesEmptyState } from "@/components/profile-table/empty-states";

/** An empty group, or a search that matched nothing. */
export function ListEmptyState({ list }: { list: ProfileList }) {
  const { props, allProfiles } = list;
  const { selectedGroupId } = props;
  const groupIsEmpty =
    Boolean(selectedGroupId) &&
    selectedGroupId !== "__all__" &&
    !allProfiles.some((profile) => profile.group_id === selectedGroupId);
  return (
    <ProfilesEmptyState
      kind={groupIsEmpty ? "group" : "filtered"}
      onCreateProfile={props.onCreateProfile}
      onImportProfiles={props.onImportProfiles}
      onClearFilters={props.onClearFilters}
      onCreateProfileInGroup={props.onCreateProfileInGroup}
      onMoveProfilesHere={props.onMoveProfilesHere}
    />
  );
}
