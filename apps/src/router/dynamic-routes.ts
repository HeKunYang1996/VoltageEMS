import { markRaw, defineAsyncComponent } from 'vue'
import type { RouteItem } from '@/types/menu'
import homeIcon from '@/assets/icons/sidebar-home.svg'
import devicesIcon from '@/assets/icons/sidebar-devices.svg'
import alarmIcon from '@/assets/icons/sidebar-alarm.svg'
import controlIcon from '@/assets/icons/sidebar-control.svg'
import statisticsIcon from '@/assets/icons/sidebar-statistics.svg'
import settingIcon from '@/assets/icons/sidebar-setting.svg'

// 工具：安全的异步组件（避免被代理）

export const dynamicRoutes: RouteItem[] = [
  {
    path: '/home',
    name: 'home',
    component: () => import('@/views/HomeView/index.vue'),
    meta: {
      isSubMenu: false,
      activeNav: '/home',
      icon: homeIcon,
      title: 'Home',
      roles: ['Admin', 'Viewer', 'Engineer'],
    },
  },
  {
    path: '/devices',
    name: 'devices',
    component: () => import('@/views/Devices/index.vue'),
    meta: {
      isSubMenu: false,
      activeNav: '/devices',
      icon: devicesIcon,
      title: 'Device Center',
      roles: ['Admin', 'Viewer', 'Engineer'],
    },
    children: [
      {
        path: ':legacy(.*)*',
        name: 'devicesLegacy',
        redirect: '/devices',
        meta: { activeNav: '/devices', roles: ['Admin', 'Viewer', 'Engineer'] },
      },
    ],
  },
  {
    path: '/alarm',
    name: 'alarm',
    meta: {
      isSubMenu: true,
      activeNav: '/alarm',
      icon: alarmIcon,
      title: 'Alarm',
      roles: ['Admin', 'Viewer', 'Engineer'],
    },
    children: [
      {
        path: 'alarmCurrentRecords',
        name: 'alarmCurrentRecords',
        component: () => import('@/views/Alarm/AlarmCurrentRecords/index.vue'),
        meta: {
          title: 'Current Records',
          activeNav: '/alarm/alarmCurrentRecords',
          roles: ['Admin', 'Viewer', 'Engineer'],
        },
      },
      {
        path: 'alarmHistoryRecords',
        name: 'alarmHistoryRecords',
        component: () => import('@/views/Alarm/AlarmHistoryRecords/index.vue'),
        meta: {
          title: 'History Records',
          activeNav: '/alarm/alarmHistoryRecords',
          roles: ['Admin', 'Viewer', 'Engineer'],
        },
      },
      {
        path: 'ruleManagement',
        name: 'ruleManagement',
        component: () => import('@/views/Alarm/RulesManagement/index.vue'),
        meta: {
          title: 'Rule Management',
          activeNav: '/alarm/ruleManagement',
          roles: ['Admin', 'Engineer', 'Viewer'],
        },
      },
    ],
  },
  {
    path: '/control',
    name: 'control',
    redirect: '/control/historyRecords',
    meta: {
      isSubMenu: true,
      activeNav: '/control',
      icon: controlIcon,
      title: 'Control',
      roles: ['Admin', 'Viewer', 'Engineer'],
    },
    children: [
      {
        path: 'historyRecords',
        name: 'controlHistoryRecords',
        component: () => import('@/views/Control/ControlRecord/index.vue'),
        meta: {
          title: 'History Records',
          activeNav: '/control/historyRecords',
          roles: ['Admin', 'Viewer', 'Engineer'],
        },
      },
    ],
  },
  {
    path: '/statistics',
    name: 'statistics',
    redirect: '/statistics/overview',
    meta: {
      isSubMenu: true,
      title: 'Statistics',
      activeNav: '/statistics',
      icon: statisticsIcon,
      roles: ['Admin', 'Viewer', 'Engineer'],
    },
    children: [
      {
        path: 'overview',
        name: 'statisticsOverview',
        component: () => import('@/views/Statistics/Overview.vue'),
        meta: {
          title: 'Overview',
          activeNav: '/statistics/overview',
          roles: ['Admin', 'Viewer', 'Engineer'],
        },
      },
      {
        path: 'curves',
        name: 'statisticsCurves',
        component: () => import('@/views/Statistics/Curves.vue'),
        meta: {
          title: 'Curves',
          activeNav: '/statistics/curves',
          roles: ['Admin', 'Viewer', 'Engineer'],
        },
      },
    ],
  },
  {
    path: '/setting',
    name: 'setting',
    meta: {
      isSubMenu: true,
      activeNav: '/setting',
      icon: settingIcon,
      title: 'Setting',
      roles: ['Admin', 'Engineer'],
    },
    children: [
      {
        path: 'systemSetting',
        name: 'systemSetting',
        component: () => import('@/views/Setting/SystemSetting/index.vue'),
        meta: {
          title: 'System Setting',
          activeNav: '/setting/systemSetting',
          roles: ['Admin', 'Engineer'],
        },
      },
      {
        path: 'userManagement',
        name: 'userManagement',
        component: () => import('@/views/Setting/UserManagement/index.vue'),
        meta: {
          title: 'User Management',
          activeNav: '/setting/userManagement',
          roles: ['Admin'],
        },
      },
    ],
  },
]
