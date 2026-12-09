<template>
  <div class="sidebar" :class="{ collapse: globalStore.isCollapse }">
    <div class="sidebar__header" :class="{ collapse: globalStore.isCollapse }">
      <img
        class="sidebar__header-img"
        :class="{ collapse: globalStore.isCollapse }"
        :src="sidebarLogo"
        alt="Voltage MGS"
      />
    </div>

    <nav class="sidebar__nav">
      <el-menu
        :collapse="globalStore.isCollapse"
        :default-active="activeMenuPath"
        router
        :unique-opened="true"
      >
        <template v-for="item in filterRoutesList" :key="item.path">
          <el-sub-menu
            v-if="item.meta.isSubMenu"
            :index="item.meta.activeNav"
            class="sidebar__subMenu"
          >
            <template #title>
              <img
                v-if="item.meta.icon"
                :src="item.meta.icon"
                class="sidebar__subMenu-img"
                :class="{ collapse: globalStore.isCollapse }"
                alt=""
              />
              <span class="sidebar__subMenu-title">{{ item.meta.title }}</span>
            </template>
            <el-menu-item
              v-for="child in item.children"
              :key="child.path"
              :index="child.meta.activeNav"
            >
              <span>{{ child.meta.title }}</span>
            </el-menu-item>
          </el-sub-menu>
          <el-menu-item v-else :index="item.meta.activeNav" class="sidebar__menu-item">
            <img
              v-if="item.meta.icon"
              :src="item.meta.icon"
              class="sidebar__subMenu-img"
              :class="{ collapse: globalStore.isCollapse }"
              alt=""
            />
            <span class="sidebar__menu-text">{{ item.meta.title }}</span>
          </el-menu-item>
        </template>
      </el-menu>
    </nav>

    <div class="sidebar__footer" :class="{ collapse: globalStore.isCollapse }">
      <div
        class="sidebar__footer-shrink"
        :class="{ collapse: globalStore.isCollapse }"
        @click="handleShrink"
      ></div>
    </div>
  </div>
</template>

<script setup lang="ts">
import sidebarLogo from '@/assets/images/home-topology/voltage-mgs.svg'
import { useGlobalStore } from '@/stores/global'
import { useRoute } from 'vue-router'
import { getFilteredRoutesForSidebar } from '@/router/injector'
const globalStore = useGlobalStore()
const route = useRoute()
const filterRoutesList = computed(() => getFilteredRoutesForSidebar())
const activeMenuPath = ref<string>('/home')

// 监听路由变化，更新激活的菜单
watch(
  route,
  (newPath) => {
    // console.log(newPath)
    activeMenuPath.value = newPath.meta.activeNav as string
  },
  { immediate: true },
)

const handleShrink = () => {
  globalStore.isCollapse = !globalStore.isCollapse
}
</script>

<style lang="scss" scoped>
.sidebar {
  position: relative;
  height: 100vh;
  padding: 0.2rem 0;
  background: var(--vt-bg-glass-strong);
  border-right: 0.01rem solid;
  border-image-source: var(--vt-border-gradient-strong);
  backdrop-filter: var(--vt-backdrop-blur);
  display: flex;
  flex-direction: column;
  background: #54628c66;
  transition: width 0.3s ease-in-out;
  width: var(--vt-nav-width);

  &.collapse {
    width: var(--vt-nav-collapsed-width);
  }

  .sidebar__header {
    width: 100%;
    display: flex;
    justify-content: center;
    align-items: center;
    margin: 0.2rem auto;

    .sidebar__header-img {
      display: block;
      width: 1.23rem;
      height: 0.56rem;
      margin-bottom: 0.13rem;
      object-fit: contain;

      &.collapse {
        width: 0.5rem;
        height: 0.686rem;
        margin-bottom: 0;
      }
    }
  }

  .sidebar__logo {
    display: flex;
    align-items: center;
    gap: 0.12rem;

    .sidebar__logo-text {
      font-size: var(--vt-font-size-lg);
      font-weight: var(--vt-font-weight-semibold);
      color: var(--vt-text-primary);
      font-family: var(--vt-font-family-heading, 'Montserrat', sans-serif);
    }
  }

  .sidebar__nav {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior-y: contain;
    padding: var(--vt-chrome-padding);
    padding-top: 0.29rem;

    .sidebar__menu-item {
    }
  }

  .sidebar__subMenu-img {
    width: 0.24rem;
    height: 0.24rem;
    margin-right: 0.1rem; // 默认展开

    &.collapse {
      margin-right: 0;
    }
  }

  .sidebar__menu-text {
    font-weight: var(--vt-font-weight-bold);
    font-size: var(--vt-font-size-base);
  }

  .sidebar__subMenu-title {
    font-family: var(--vt-font-family-base);
    font-weight: var(--vt-font-weight-bold);
    font-size: var(--vt-font-size-base);
    letter-spacing: 0%;
    color: var(--vt-text-primary);
  }

  .sidebar__footer {
    position: relative;
    right: 0;
    bottom: 0;
    padding: 0 0.2rem;
    display: flex;
    flex-direction: row-reverse;
    transition: all 0.3s ease;
    justify-content: flex-start;
    align-items: center;

    &.collapse {
      justify-content: center;
      align-items: center;
    }

    .sidebar__footer-shrink {
      background-image: url('@/assets/icons/sidebar-shrink.svg');
      background-size: 100% 100%;
      background-repeat: no-repeat;
      background-position: center;
      width: 0.24rem;
      height: 0.24rem;
      cursor: pointer;

      &.collapse {
        background-image: url('@/assets/icons/sidebar-grow.svg');
      }
    }
  }
}
</style>
